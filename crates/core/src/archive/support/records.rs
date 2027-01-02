//! The support records. Keep them in step with the code: the tests in
//! `support/tests.rs` compare them with the compiled provider descriptors,
//! the repository's fixtures and tests, the release targets and
//! `docs/formats.md`.

use super::{
    CodecRecord, Dependency, Distribution, Evidence, FeatureRecord, FormatRecord, OperationRecord,
    PreviewHostRecord, PreviewHostSource, ProviderRecord, ProviderRoute, SharedExtensions,
    SupportFeature as F, SupportOperation as O, SupportStatus as S, ZIP_PACKAGES, owned,
};
use crate::archive::ace::PROVIDER as ACE_PROVIDER;
use crate::archive::arc::PROVIDER as ARC_PROVIDER;
use crate::archive::arj::PROVIDER as ARJ_PROVIDER;
use crate::archive::asar::PROVIDER as ASAR_PROVIDER;
use crate::archive::cab::CAB_PROVIDER;
use crate::archive::chm::PROVIDER as CHM_PROVIDER;
use crate::archive::compound::PROVIDER as COMPOUND_PROVIDER;
use crate::archive::engines::PROVIDER as ENGINE_PROVIDER;
use crate::archive::games::PROVIDER as GAME_PROVIDER;
use crate::archive::installers::PROVIDER as INSTALLER_PROVIDER;
use crate::archive::installshield::PROVIDER as INSTALLSHIELD_PROVIDER;
use crate::archive::lha::PROVIDER as LHA_PROVIDER;
use crate::archive::outlook::PROVIDER as OUTLOOK_PROVIDER;
use crate::archive::package::{CONTAINER_PROVIDER, PACKAGE_PROVIDER, PackageFormat};
use crate::archive::rar::{RAR_PROVIDER, RARS_VERSION};
use crate::archive::sevenz::{PROVIDER as SEVENZ_PROVIDER, VERSION as SEVENZ_VERSION};
use crate::archive::stream::{STREAM_PROVIDER, StreamFormat};
use crate::archive::tar::{TAR_PROVIDER, TarVariant};
use crate::archive::views::{
    PROVIDER as OBJECT_PROVIDER, disk::PROVIDER as DISK_PROVIDER, mac::PROVIDER as MAC_PROVIDER,
    mac::stuffit::PROVIDER as STUFFIT_PROVIDER, mail::PROVIDER as MAIL_PROVIDER,
};
use crate::archive::wim::WIM_PROVIDER;
use crate::level::Level;

/// The release targets in `release/targets.json`.
pub(super) const SIX_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
];

/// Where the matrix rows come from.
pub const MATRIX_SOURCE: &str =
    "epic #6 (\"Complete family coverage\", decomposition of 2026-11-28)";

/// The "Original family/row" column of the epic #6 matrix, verbatim.
pub const MATRIX_ROWS: &[&str] = &[
    "ZIP/ZIP64 Stored/Deflate/basic edits",
    "Extended ZIP codecs/AES-256 read-create-rewrite/legacy encrypted input/comments",
    "ZIP aliases JAR/WAR/EAR/EPUB/APK/OOXML/CBZ, CBR/CB7/CBT",
    "7z, solid/non-solid, codecs/filters, encrypted headers/content",
    "7z volumes and Windows SFX creation",
    "USTAR/PAX/GNU TAR and compressed TAR",
    "gzip/zlib/Deflate/bzip2/XZ/LZMA/LZMA2/Zstandard/Brotli/LZIP/.Z",
    "RAR generations/RAR5/new versions/solid/passwords/volumes/recovery",
    "AR/DEB/CPIO/CPGZ/RPM/XAR",
    "CAB None/MSZIP/LZX/Quantum, cabinet sets",
    "WIM/split WIM/ESD/solid variants",
    "LHA/LZH/ARJ/CHM/HXS",
    "Numbered raw byte splits/native ZIP/7z/RAR/SFX volumes",
    "PE EXE/DLL/SYS sections/resource tree/overlay",
    "ELF/Mach-O universal/COFF/TE",
    "SFX and embedded archive alternate views",
    "MSI/MSM tables and logical payload tree",
    "NSIS",
    "Inno Setup",
    "InstallShield CAB/HDR/old .Z/EXE wrappers",
    "Wise/Setup Factory/CreateInstall/Gentee/VISE",
    "Install4j",
    "ISO-9660/Joliet/Rock Ridge/UDF",
    "NRG/CUE-BIN/MDF-MDS/ISZ",
    "MBR/GPT/Apple Partition Map",
    "Raw/VDI/VMDK/VHD-VHDX/QCOW-QCOW2/XVA",
    "DMG/UDIF compressed/encrypted",
    "FAT/NTFS/ext2/ext3/ext4",
    "HFS/HFS+/APFS",
    "SquashFS/CramFS",
    "exFAT",
    "UEFI/FFS/Intel HEX",
    "OLE/CFB compound storage",
    "MIME/EML/MHT/MBox",
    "PST/OST",
    "TBB/TNEF-winmail.dat",
    "PDF attachments/annotations/scripts/metadata/images/media",
    "PDB/MSF/MSFZ",
    "SWF/compressed SWF/FLV",
    "Egosoft CAT/PCK/PBD/PBB; FreeSpace VP; Relic BIG/SGA",
    "Valve VPK/GCF/WAD/XZP/PAK/BSP/VBSP",
    "MPQ/MoPaQ/relevant SC2 variants",
    "Ren'Py RPA/RGSS/Zanzarah PAK/Godot PCK/WolfRPG/Unity",
    "SIT/SITX/HQX/MacBinary/AppleDouble/resource forks",
    "ACE/classic ARC/HA",
    "IMP/AIN/UC2/RK/Limit-LIM/old JAR .j",
    "User helper formats/Windows WCX/Observer compatibility",
];

const ZIP_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "arcforge-zip",
        version: "9.10.1+arcforge",
        features: &[
            "aes-crypto",
            "deflate-flate2-zlib-rs",
            "deflate-miniz-oxide",
        ],
    },
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "zlib-rs",
        version: "0.6.9",
        features: &[],
    },
    Dependency {
        name: "miniz_oxide",
        version: "0.9.1",
        features: &["with-alloc"],
    },
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
    Dependency {
        name: "deflate64",
        version: "0.1.10",
        features: &[],
    },
    Dependency {
        name: "bzip2",
        version: "0.6.1",
        features: &["default"],
    },
    Dependency {
        name: "libbz2-rs-sys",
        version: "0.2.7",
        features: &[],
    },
    Dependency {
        name: "arcforge-lzma-rust2",
        version: "0.27.1+arcforge",
        features: &["std", "xz"],
    },
    Dependency {
        name: "ruzstd",
        version: "0.9.1",
        features: &["std", "hash"],
    },
    Dependency {
        name: "ppmd-rust",
        version: "1.5.0",
        features: &[],
    },
    // WinZip AES: the cipher, the authentication code, the key derivation
    // and the system's random numbers for the salts.
    Dependency {
        name: "aes",
        version: "0.9.4",
        features: &[],
    },
    Dependency {
        name: "hmac",
        version: "0.13.0",
        features: &[],
    },
    Dependency {
        name: "sha1",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "pbkdf2",
        version: "0.13.0",
        features: &[],
    },
    Dependency {
        name: "getrandom",
        version: "0.4.3",
        features: &["std"],
    },
];

pub const PROVIDERS: &[ProviderRecord] = &[
    ProviderRecord {
        id: "zip-rs",
        version: "9.10.1",
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: ZIP_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file whose first bytes are a ZIP signature",
    },
    ProviderRecord {
        id: "zip-scan",
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[
            Dependency {
                name: "flate2",
                version: "1.1.11",
                features: &["zlib-rs", "runtime_detection"],
            },
            Dependency {
                name: "zlib-rs",
                version: "0.6.9",
                features: &[],
            },
        ],
        targets: SIX_TARGETS,
        entry_point: "explicit: Scan for Entries on a ZIP whose directory is missing or damaged",
    },
    ProviderRecord {
        id: STREAM_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: STREAM_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: a stream signature, a .br, .zz or .lzma name when no signature matches, or explicit selection of raw Deflate or raw LZMA2",
    },
    ProviderRecord {
        id: TAR_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: TAR_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file whose first 512 bytes are a TAR header with a valid checksum, or a compressed stream whose first 512 decoded bytes are",
    },
    ProviderRecord {
        id: CONTAINER_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: PACKAGE_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file that starts with an ar, Apple Archive or XAR signature or a valid CPIO header, or a compressed stream whose decoded start is a CPIO header",
    },
    ProviderRecord {
        id: PACKAGE_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: PACKAGE_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file that starts with the RPM signature or an old DEB's version line, an ar archive whose first member is debian-binary, or a XAR whose table of contents names PackageInfo or Distribution",
    },
    ProviderRecord {
        id: CAB_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: CAB_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file that starts with MSCF and four zero bytes",
    },
    ProviderRecord {
        id: WIM_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: WIM_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file whose first bytes are the MSWIM signature",
    },
    ProviderRecord {
        id: DISK_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: DISK_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: checked disk signatures and an explicit raw disk view",
    },
    ProviderRecord {
        id: OBJECT_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: OBJECT_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: object headers, game resource directories, Intel HEX lines and UEFI file or volume headers, or explicit PDF contents",
    },
    ProviderRecord {
        id: MAIL_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[
            Dependency {
                name: "crc32fast",
                version: "1.5.6",
                features: &[],
            },
            Dependency {
                name: "encoding_rs",
                version: "0.8.44",
                features: &[],
            },
            Dependency {
                name: "jiff",
                version: "1.0.3",
                features: &[],
            },
        ],
        targets: SIX_TARGETS,
        entry_point: "registered: a mail header block, a mailbox From line, the signature of a TNEF stream or a message base of The Bat!, or a .eml, .mht, .mbox or .tbb name",
    },
    ProviderRecord {
        id: MAC_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[Dependency {
            name: "jiff",
            version: "1.0.3",
            features: &[],
        }],
        targets: SIX_TARGETS,
        entry_point: "registered: the BinHex line, the AppleSingle or AppleDouble signature, a MacBinary header, or a .hqx name",
    },
    ProviderRecord {
        id: STUFFIT_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[
            Dependency {
                name: "flate2",
                version: "1.1.11",
                features: &["zlib-rs", "runtime_detection"],
            },
            Dependency {
                name: "crc32fast",
                version: "1.5.6",
                features: &[],
            },
            Dependency {
                name: "jiff",
                version: "1.0.3",
                features: &[],
            },
        ],
        targets: SIX_TARGETS,
        entry_point: "registered: the signatures of StuffIt 1.5 to 4.5 and of StuffIt 5 to 7 at the start of the supplied file or archive entry",
    },
    ProviderRecord {
        id: COMPOUND_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[],
        targets: SIX_TARGETS,
        entry_point: "registered: the eight-byte compound file signature and a checked sector layout",
    },
    ProviderRecord {
        id: RAR_PROVIDER,
        version: RARS_VERSION,
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: RAR_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file whose first bytes are a RAR signature, or a program with a RAR archive in its first 8 MiB that no other provider claims",
    },
    ProviderRecord {
        id: SEVENZ_PROVIDER,
        version: SEVENZ_VERSION,
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[
            Dependency {
                name: "sevenz-rust2",
                version: "0.30.0",
                features: &["compress", "aes256"],
            },
            Dependency {
                name: "lzma-rust2",
                version: "0.27.0",
                features: &["std", "optimization"],
            },
            Dependency {
                name: "arcforge-lzma-rust2",
                version: "0.27.1+arcforge",
                features: &["std", "encoder", "lzip", "xz"],
            },
            Dependency {
                name: "flate2",
                version: "1.1.11",
                features: &["zlib-rs", "runtime_detection"],
            },
            Dependency {
                name: "bzip2",
                version: "0.6.1",
                features: &["default"],
            },
            Dependency {
                name: "deflate64",
                version: "0.1.10",
                features: &[],
            },
            Dependency {
                name: "ppmd-rust",
                version: "1.5.0",
                features: &[],
            },
            Dependency {
                name: "ruzstd",
                version: "0.9.1",
                features: &["std", "hash"],
            },
            Dependency {
                name: "brotli",
                version: "9.1.3",
                features: &["std"],
            },
            Dependency {
                name: "crc32fast",
                version: "1.5.6",
                features: &[],
            },
        ],
        targets: SIX_TARGETS,
        entry_point: "registered: opening a file whose first bytes are the 7z signature",
    },
    ProviderRecord {
        id: LHA_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[Dependency {
            name: "delharc",
            version: "0.8.0",
            features: DELHARC_FEATURES,
        }],
        targets: SIX_TARGETS,
        entry_point: "registered: LHA, LArc and PMarc member headers at the start of the supplied file or archive entry",
    },
    ProviderRecord {
        id: ARJ_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[Dependency {
            name: "crc32fast",
            version: "1.5.6",
            features: &[],
        }],
        targets: SIX_TARGETS,
        entry_point: "registered: an ARJ main header with the right size and CRC-32 at the start of the supplied file or archive entry",
    },
    ProviderRecord {
        id: CHM_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[Dependency {
            name: "lzxd",
            version: "0.2.7",
            features: &[],
        }],
        targets: SIX_TARGETS,
        entry_point: "registered: the ITSF signature and a version number at the start of the supplied file or archive entry",
    },
    ProviderRecord {
        id: INSTALLSHIELD_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: INSTALLSHIELD_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: the signature of an InstallShield cabinet or of an InstallShield 3 archive at the start of the supplied file or archive entry",
    },
    ProviderRecord {
        id: INSTALLER_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: INSTALLER_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: the header of an install4j, Wise or CreateInstall installer after a Windows program, or the lengths that an install4j shell script states",
    },
    ProviderRecord {
        id: GAME_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: GAME_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: the signature of a Valve VPK, a Source map, a FreeSpace VP, a Homeworld BIG, a Relic SGA or a packed file of an X game at the start of the supplied file or archive entry, or the whole index of a Quake map, a Zanzarah PAK or a catalog of an X game",
    },
    ProviderRecord {
        id: ENGINE_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: ENGINE_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: the signature of a game archive at the start of the supplied file or archive entry, or of a Godot PCK at the end of a program",
    },
    ProviderRecord {
        id: ASAR_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: ASAR_DEPENDENCIES,
        targets: SIX_TARGETS,
        entry_point: "registered: the four lengths and the start of the JSON list at the start of the supplied file or archive entry",
    },
    ProviderRecord {
        id: OUTLOOK_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[
            Dependency {
                name: "crc32fast",
                version: "1.5.6",
                features: &[],
            },
            Dependency {
                name: "encoding_rs",
                version: "0.8.44",
                features: &[],
            },
            Dependency {
                name: "flate2",
                version: "1.1.11",
                features: &["zlib-rs", "runtime_detection"],
            },
            Dependency {
                name: "jiff",
                version: "1.0.3",
                features: &[],
            },
        ],
        targets: SIX_TARGETS,
        entry_point: "registered: the signature of an Outlook file at the start of the supplied file or archive entry",
    },
    ProviderRecord {
        id: ARC_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[Dependency {
            name: "delharc",
            version: "0.8.0",
            features: DELHARC_FEATURES,
        }],
        targets: SIX_TARGETS,
        entry_point: "registered: an ARC header at the start of the supplied file or archive entry, and the start of another one where its file ends; or the first header alone in a file named .arc, .ark or .pak",
    },
    ProviderRecord {
        id: ACE_PROVIDER,
        version: env!("CARGO_PKG_VERSION"),
        route: ProviderRoute::NativeRust,
        distribution: Distribution::Bundled,
        dependencies: &[Dependency {
            name: "crc32fast",
            version: "1.5.6",
            features: &[],
        }],
        targets: SIX_TARGETS,
        entry_point: "registered: an ACE main header at the start of the supplied file or archive entry, or after the program of a self-extracting archive",
    },
];

const DELHARC_FEATURES: &[&str] = &[
    "std",
    "no-unsafe-assertions",
    "lh1",
    "lhx",
    "lz",
    "pm",
    "extend",
];

/// The parsers are ArcForge's own (docs/packages.md). These read the XML of
/// a XAR and compute the digests that packages record; the decoders are the
/// ones of `stream-rs`.
const PACKAGE_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "ferrosys-lzfse",
        version: "0.9.0",
        features: &[],
    },
    Dependency {
        name: "lz4_flex",
        version: "0.14.2",
        features: &["std", "safe-encode", "safe-decode", "checked-decode"],
    },
    Dependency {
        name: "quick-xml",
        version: "0.41.0",
        features: &[],
    },
    Dependency {
        name: "md-5",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "sha1",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "sha2",
        version: "0.10.9",
        features: &[],
    },
    Dependency {
        name: "sha3",
        version: "0.10.8",
        features: &[],
    },
];

/// The rars build ArcForge pins (docs/reference/rars.md) and the
/// crates it decodes, decrypts and hashes with, as `Cargo.lock` pins them.
/// No C library is linked.
const RAR_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "arcforge-rars",
        version: RARS_VERSION,
        features: &["default"],
    },
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
    Dependency {
        name: "blake2s_simd",
        version: "1.0.5",
        features: &[],
    },
    Dependency {
        name: "aes",
        version: "0.9.4",
        features: &[],
    },
    Dependency {
        name: "hmac",
        version: "0.13.0",
        features: &[],
    },
    Dependency {
        name: "sha1",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "sha2",
        version: "0.11.3",
        features: &[],
    },
    Dependency {
        name: "chardetng",
        version: "1.0.0",
        features: &[],
    },
    Dependency {
        name: "encoding_rs",
        version: "0.8.44",
        features: &[],
    },
    Dependency {
        name: "rayon",
        version: "1.12.0",
        features: &[],
    },
];

/// LZMA for UEFI volumes, and the crates that unpack, decrypt and check the
/// files of a PDF, as `Cargo.lock` pins them. The PDF parser, its RC4 and its
/// other filters are in ArcForge (docs/pdf.md).
const OBJECT_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "arcforge-lzma-rust2",
        version: "0.27.1+arcforge",
        features: &["std", "xz"],
    },
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "aes",
        version: "0.9.4",
        features: &[],
    },
    Dependency {
        name: "cbc",
        version: "0.2.1",
        features: &[],
    },
    Dependency {
        name: "md-5",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "sha2",
        version: "0.10.9",
        features: &[],
    },
];

/// The crates behind disk images, as `Cargo.lock` pins them: the checksums of
/// partition tables, and the compressed blocks of file systems, virtual disks
/// and DMG images. The LZO decoder is in ArcForge.
const DISK_DEPENDENCIES: &[Dependency] = &[
    // Encrypted DMG images: the data, the key that the password opens, and
    // the hash of both.
    Dependency {
        name: "aes",
        version: "0.9.4",
        features: &[],
    },
    Dependency {
        name: "cbc",
        version: "0.2.1",
        features: &[],
    },
    Dependency {
        name: "des",
        version: "0.9.0",
        features: &[],
    },
    Dependency {
        name: "sha1",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "bzip2",
        version: "0.6.1",
        features: &["default"],
    },
    Dependency {
        name: "arcforge-lzma-rust2",
        version: "0.27.1+arcforge",
        features: &["std", "xz"],
    },
    Dependency {
        name: "lz4_flex",
        version: "0.14.2",
        features: &["std", "safe-decode", "checked-decode"],
    },
    Dependency {
        name: "zstd-codec",
        version: "0.10.2",
        features: &["std"],
    },
    Dependency {
        name: "ferrosys-lzfse",
        version: "0.9.0",
        features: &[],
    },
    Dependency {
        name: "encoding_rs",
        version: "0.8.44",
        features: &[],
    },
];

/// The crates behind cabinets, as `Cargo.lock` pins them: MSZIP through
/// flate2's zlib-rs backend, LZX through lzxd.
const CAB_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "zlib-rs",
        version: "0.6.9",
        features: &[],
    },
    Dependency {
        name: "lzxd",
        version: "0.2.7",
        features: &[],
    },
];

/// The readers and the PKWARE decoder are ArcForge's own
/// (docs/installshield.md).
const INSTALLSHIELD_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "md-5",
        version: "0.11.0",
        features: &[],
    },
];

/// The parsers and the LZGE decoder are in ArcForge (docs/setup-programs.md).
/// These decode the files of a ZIP and compare them, as `Cargo.lock` pins
/// them.
const INSTALLER_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "arcforge-lzma-rust2",
        version: "0.27.1+arcforge",
        features: &["std", "xz"],
    },
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
];

/// The readers are in ArcForge (docs/game-archives.md). These compare the
/// checksums and unpack files, as `Cargo.lock` pins them.
const GAME_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "zlib-rs",
        version: "0.6.9",
        features: &[],
    },
    Dependency {
        name: "lzma-rust2",
        version: "0.27.0",
        features: &["std", "optimization"],
    },
    Dependency {
        name: "md-5",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
];

/// The parsers are in ArcForge (docs/game-engines.md). These compare the
/// files and unpack the data, as `Cargo.lock` pins them.
const ENGINE_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
    Dependency {
        name: "md-5",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "bzip2",
        version: "0.6.1",
        features: &["default"],
    },
    Dependency {
        name: "lz4_flex",
        version: "0.14.2",
        features: &["std", "safe-encode", "safe-decode", "checked-decode"],
    },
    Dependency {
        name: "arcforge-lzma-rust2",
        version: "0.27.1+arcforge",
        features: &["std", "xz"],
    },
    Dependency {
        name: "ruzstd",
        version: "0.9.1",
        features: &["std", "hash"],
    },
];

/// The reader is ArcForge's own crate `arcforge-asar` (docs/asar.md). It reads
/// the list and compares the files with these, as `Cargo.lock` pins them.
const ASAR_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "serde_json",
        version: "1.0.157",
        features: &["default"],
    },
    Dependency {
        name: "sha2",
        version: "0.10.9",
        features: &[],
    },
];

/// The parser and the codecs are in ArcForge (docs/wim.md). These compare the
/// hashes and read the XML, as `Cargo.lock` pins them.
const WIM_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "sha1",
        version: "0.11.0",
        features: &[],
    },
    Dependency {
        name: "quick-xml",
        version: "0.41.0",
        features: &[],
    },
];

/// The pure-Rust codec crates behind single-file streams, as `Cargo.lock`
/// pins them. No C library is linked.
const STREAM_DEPENDENCIES: &[Dependency] = &[
    Dependency {
        name: "flate2",
        version: "1.1.11",
        features: &["zlib-rs", "runtime_detection"],
    },
    Dependency {
        name: "zlib-rs",
        version: "0.6.9",
        features: &[],
    },
    Dependency {
        name: "miniz_oxide",
        version: "0.9.1",
        features: &["with-alloc"],
    },
    Dependency {
        name: "crc32fast",
        version: "1.5.6",
        features: &[],
    },
    Dependency {
        name: "bzip2",
        version: "0.6.1",
        features: &["default"],
    },
    Dependency {
        name: "libbz2-rs-sys",
        version: "0.2.7",
        features: &[],
    },
    Dependency {
        name: "arcforge-lzma-rust2",
        version: "0.27.1+arcforge",
        features: &["std", "encoder", "lzip", "xz"],
    },
    Dependency {
        name: "ruzstd",
        version: "0.9.1",
        features: &["std", "hash"],
    },
    Dependency {
        name: "zstd-codec",
        version: "0.10.2",
        features: &["std"],
    },
    Dependency {
        name: "lz4_flex",
        version: "0.14.2",
        features: &["std", "safe-encode", "safe-decode", "checked-decode"],
    },
    Dependency {
        name: "twox-hash",
        version: "2.1.5",
        features: &["xxhash32"],
    },
    Dependency {
        name: "brotli",
        version: "9.1.3",
        features: &["std"],
    },
    Dependency {
        name: "brotli-decompressor",
        version: "6.4.1",
        features: &[],
    },
];

/// ArcForge reads and writes TAR itself (docs/decisions/tar-provider.md);
/// a compressed TAR uses the stream codecs.
const TAR_DEPENDENCIES: &[Dependency] = STREAM_DEPENDENCIES;

/// The ZIP regressions that run in `cargo xtask check` on every target.
const ZIP_EVIDENCE: Evidence = Evidence {
    id: "zip",
    fixtures: &[
        "tests/fixtures/python-zipfile.hex",
        "tests/fixtures/python-zip64.hex",
    ],
    tests: &[
        "apps/arcforge-cli/tests/archive.rs::independent_python_zip_lists_inspects_and_previews_without_changing_source",
        "apps/arcforge-cli/tests/archive.rs::test_reads_every_entry_and_goes_on_past_a_damaged_one",
        "apps/arcforge-cli/tests/archive.rs::hash_streams_entry_bytes_and_checks_the_expected_sha256",
        "apps/arcforge-cli/tests/archive.rs::info_and_commands_use_zip64_capabilities_from_the_opened_bytes",
        "apps/arcforge-cli/tests/archive.rs::delete_writes_a_new_archive_without_changing_the_original",
        "crates/core/src/archive/extraction_tests.rs::independent_deflate_fixture_extracts_both_complete_files",
        "crates/core/src/archive/provider_tests/creation.rs::creates_a_verified_archive_with_an_empty_folder_and_preserved_input",
    ],
    cases: &[
        "zip/cpython-zipfile/",
        "zip64/cpython-zip64/",
        "zip/manifest-inputs/create",
    ],
};

/// The methods of ZIP beyond Stored and Deflate, read from archives of
/// 7-Zip, CPython and libarchive (#77).
const ZIP_METHODS_EVIDENCE: Evidence = Evidence {
    id: "zip-methods",
    fixtures: &["tests/fixtures/zip-method-corpus.hex"],
    tests: &[
        "crates/core/src/archive/provider_tests/methods.rs::every_method_of_7_zip_reads_plain_and_under_both_ciphers",
        "crates/core/src/archive/provider_tests/methods.rs::zstandard_and_the_methods_of_cpython_and_libarchive_read",
        "crates/core/src/archive/provider_tests/methods.rs::damaged_data_of_every_plain_method_is_refused",
        "crates/core/src/archive/provider_tests/methods.rs::a_decoder_that_needs_more_memory_than_allowed_says_how_much",
        "crates/core/src/archive/provider_tests/methods.rs::an_unknown_method_names_the_methods_that_read",
        "apps/arcforge-cli/tests/archive/zip_passwords.rs::archives_of_other_programs_are_tested_hashed_and_extracted",
    ],
    cases: &["zip/7zip-26.06-methods/"],
};

/// Encrypted ZIPs: read from archives of 7-Zip, libarchive, pyzipper and
/// Info-ZIP, and written for 7-Zip to read (#77).
const ZIP_ENCRYPTION_EVIDENCE: Evidence = Evidence {
    id: "zip-encryption",
    fixtures: &["tests/fixtures/zip-method-corpus.hex"],
    tests: &[
        "crates/core/src/archive/provider_tests/methods.rs::every_aes_key_length_reads",
        "crates/core/src/archive/provider_tests/methods.rs::both_versions_of_winzip_aes_read",
        "crates/core/src/archive/provider_tests/methods.rs::a_password_is_its_utf8_bytes",
        "crates/core/src/archive/provider_tests/methods.rs::info_zip_encryption_reads_with_descriptors",
        "crates/core/src/archive/provider_tests/methods.rs::an_encrypted_entry_without_a_password_asks_for_it",
        "crates/core/src/archive/provider_tests/methods.rs::a_wrong_aes_password_is_refused_by_the_verifier",
        "crates/core/src/archive/provider_tests/methods.rs::a_wrong_zipcrypto_password_never_gives_data",
        "crates/core/src/archive/provider_tests/methods.rs::a_changed_aes_entry_is_damage_and_is_never_verified",
        "crates/core/src/archive/provider_tests/methods.rs::unknown_encryption_is_its_own_outcome",
        "crates/core/src/archive/provider_tests/encrypted_creation.rs::a_new_zip_encrypts_every_file_with_aes_256",
        "crates/core/src/archive/provider_tests/encrypted_edits.rs::edits_keep_encrypted_files_as_they_are_and_encrypt_new_ones",
        "crates/core/src/archive/provider_tests/encrypted_edits.rs::a_new_password_encrypts_every_file",
        "crates/core/src/archive/provider_tests/encrypted_edits.rs::removing_the_password_writes_plain_files",
        "crates/core/src/archive/provider_tests/encrypted_edits.rs::a_password_change_that_fails_leaves_the_original",
        "apps/arcforge-cli/tests/archive/zip_passwords.rs::the_four_ways_an_encrypted_zip_fails_stay_apart",
        "apps/arcforge-cli/tests/archive/zip_passwords.rs::a_zip_is_created_changed_and_unlocked_with_passwords_from_standard_input",
    ],
    cases: &[
        "zip/7zip-26.06-aes256/",
        "zip/7zip-26.06-zipcrypto/",
        "zip/manifest-inputs-aes256/create",
    ],
};

const COMMENT_EVIDENCE: Evidence = Evidence {
    id: "zip-comments",
    fixtures: &["tests/fixtures/python-zipfile.hex"],
    tests: &[
        "crates/core/src/archive/provider_tests/archive_comment.rs::an_edited_comment_is_written_as_utf8_and_every_record_keeps_its_bytes",
        "crates/core/src/archive/provider_tests/archive_comment.rs::an_empty_comment_removes_it",
    ],
    cases: &[],
};

/// The split ZIP regressions (#491).
const SPLIT_ZIP_EVIDENCE: Evidence = Evidence {
    id: "split-zip",
    fixtures: &["tests/fixtures/split-zip-sets.hex"],
    tests: &[
        "crates/core/src/archive/provider_tests/split_zip.rs::info_zip_and_zip4j_sets_open_from_any_file_and_list_what_7_zip_lists",
        "crates/core/src/archive/provider_tests/split_zip.rs::preview_test_and_extract_read_entries_across_the_files_of_a_set",
        "crates/core/src/archive/provider_tests/split_zip.rs::the_open_charges_every_file_of_the_set_to_its_budget",
        "crates/core/src/archive/provider_tests/split_zip.rs::a_missing_file_is_named_and_a_chosen_one_takes_its_place",
        "crates/core/src/archive/provider_tests/split_zip.rs::a_wrong_file_chosen_for_a_part_is_refused_as_the_choice",
        "crates/core/src/archive/provider_tests/split_zip.rs::swapped_repeated_and_cut_files_are_named",
        "crates/core/src/archive/provider_tests/split_zip.rs::a_file_replaced_during_the_open_or_a_read_fails_with_source_changed",
        "crates/core/src/archive/source/split_zip.rs::disks_near_two_to_the_64_bytes_map_or_are_refused",
        "apps/arcforge-cli/tests/archive/layouts.rs::a_split_zip_lists_tests_and_extracts_from_any_of_its_files",
        "apps/arcforge-cli/tests/archive/layouts.rs::a_split_zip_names_a_missing_given_or_swapped_file",
    ],
    cases: &[],
};

/// What the ZIP provider reads of a split ZIP (#491).
const ZIP_VOLUMES: &str = "A split ZIP, name.z01, name.z02, … name.zip, as Info-ZIP's `zip -s` and zip4j write it, opens from any of its files (#491), ZIP64 sets and a central directory that runs from one file into the next included. The other files are found by name in the opened file's folder, in other capitals too, or chosen with Choose File… in the alert or `--sidecar NAME=PATH`; a missing file exits 17 and a refused one 18. The files are read where they are, as one archive, and never copied. Before an entry is listed, the end records must say how many files the set has, the directory must end where they say, and every local header must be where the directory places it; a file that is missing, out of order, a copy of another or cut short is named, and one replaced or changed during the open or an operation fails it as a changed file, at the latest at the operation's end or through the entry's CRC. Entries preview, test and extract; Info lists the files and their total size. A split ZIP is read only: editing and Save As are turned off. New Archive and `create --volume-size` write one, or with `--volume-kind numbered` a ZIP cut into name.zip.001 and on (#1125). Two files of one length that hold only the middle of one entry's data are not told apart when swapped: the entry's CRC-32 finds them when it is tested or extracted. A split ZIP's file inside another archive, or named otherwise than its set names it, is refused as a split ZIP (exit code 7), and its files joined end to end ask for the set's files by the joined file's name. A ZIP64 archive whose locator counts 0 or 1 disks is one file, and two ZIPs end to end, damaged disk fields and entry counts that disagree are refused as damaged with Scan for Entries offered, never taken for a split ZIP. A byte split of a ZIP (name.zip.001, …) is not a ZIP layout: the shared split reader opens it from any part as the joined ZIP (#84).";

/// What a save refuses in a kept or copied entry; see `check_streamable`.
const SAVE_LIMITS: &str = "Save keeps every entry's data as it is, in any method this build reads, and needs the password of encrypted ones; a symbolic link keeps its target, renamed, moved or copied too. It refuses an archive that keeps an entry it cannot read, a special entry, a folder with data, or general-purpose flags other than encryption, UTF-8 names and Deflate options. A change that would break a digital signature is refused while the signature's files stay in the package (JAR, APK, Office Open XML, OpenDocument, EPUB, NuGet, MSIX); an APK with a signing block is read only.";

const fn verified(operation: O, provider: &'static str) -> OperationRecord {
    OperationRecord {
        operation,
        status: S::Verified,
        provider: Some(provider),
        evidence: Some(&ZIP_EVIDENCE),
        pending: &[],
        note: "",
    }
}

const fn offered(
    operation: O,
    status: S,
    provider: &'static str,
    note: &'static str,
) -> OperationRecord {
    OperationRecord {
        operation,
        status,
        provider: Some(provider),
        evidence: None,
        pending: &[],
        note,
    }
}

/// `record`, backed by `evidence`.
const fn with_evidence(record: OperationRecord, evidence: &'static Evidence) -> OperationRecord {
    OperationRecord {
        evidence: Some(evidence),
        ..record
    }
}

const fn not_offered(
    operation: O,
    status: S,
    pending: &'static [u32],
    note: &'static str,
) -> OperationRecord {
    OperationRecord {
        operation,
        status,
        provider: None,
        evidence: None,
        pending,
        note,
    }
}

const fn feature(
    feature: F,
    status: S,
    pending: &'static [u32],
    note: &'static str,
) -> FeatureRecord {
    FeatureRecord {
        feature,
        status,
        evidence: None,
        pending,
        note,
    }
}

const NO_TRANSFORM: &str =
    "Files are exported with their original bytes; there is no converted representation to offer.";
const REPAIR: &str =
    "Scan for Entries lists a damaged ZIP read-only; writing a repaired archive is not offered.";

const ZIP_CODECS: &[CodecRecord] = &[
    CodecRecord {
        id: "stored",
        decode: S::Verified,
        encode: S::Verified,
        evidence: Some(&ZIP_EVIDENCE),
        pending: &[],
        note: "",
    },
    CodecRecord {
        id: "deflate",
        decode: S::Verified,
        encode: S::Verified,
        evidence: Some(&ZIP_EVIDENCE),
        pending: &[],
        note: "",
    },
    read_codec(
        "deflate64",
        "Method 9, which Windows Explorer writes for files past 2 GiB. Read only.",
    ),
    CodecRecord {
        encode: S::Partial,
        ..read_codec(
            "bzip2",
            "Method 12, levels 1 to 9. `create --compression bzip2` and the Rust library write it, and the app does not offer it: few programs besides 7-Zip, Info-ZIP and Python read it (#1121).",
        )
    },
    CodecRecord {
        encode: S::Partial,
        ..read_codec(
            "lzma",
            "Method 14, levels 1 to 9, read with the memory its dictionary needs. `create --compression lzma` and the Rust library write it, and the app does not offer it: few programs besides 7-Zip and Python read it (#1121).",
        )
    },
    read_codec(
        "zstd",
        "Method 93. Read only, with the memory its window needs.",
    ),
    read_codec(
        "xz",
        "Method 95. Read only, with the memory its dictionary needs.",
    ),
    read_codec(
        "ppmd",
        "Method 98, PPMd version I, revision 1. Read only, with the memory the entry's model asks for, up to 256 MiB.",
    ),
];

/// The app writes the two methods that Windows Explorer, macOS Archive
/// Utility and Info-ZIP read, so that a new archive opens everywhere.
const fn read_codec(id: &'static str, note: &'static str) -> CodecRecord {
    CodecRecord {
        id,
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: Some(&ZIP_METHODS_EVIDENCE),
        pending: &[],
        note,
    }
}

const RECOVERED_CODECS: &[CodecRecord] = &[
    CodecRecord {
        id: "stored",
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note: "Read only; checked against the local header's size and CRC.",
    },
    CodecRecord {
        id: "deflate",
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note: "Read only; checked against the local header's size and CRC.",
    },
];

const ZIP_FEATURES: &[FeatureRecord] = &[
    FeatureRecord {
        feature: F::ContentEncryption,
        status: S::Partial,
        evidence: Some(&ZIP_ENCRYPTION_EVIDENCE),
        pending: &[],
        note: "Files encrypted with WinZip AES (AE-1 and AE-2 with 128, 192 and 256 bits) or the old, weak ZipCrypto are previewed, tested, hashed and extracted with the password given once for the session; a file counts as verified only after its authentication code or CRC-32 matched. A missing password, a wrong one, encryption ArcForge does not read and damage are four outcomes. New archives, files added to an encrypted archive and a changed password use AES-256 (AE-2) with a random salt for each file; ZipCrypto is never written. A save copies unchanged encrypted files byte for byte after it checked the password with each, and an archive whose files have different passwords is saved only without the files the given one does not open. PKWARE's strong encryption is listed and refused.",
    },
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "Only PKWARE's strong encryption hides names, and an archive that uses it is refused. The names, sizes and times in any other encrypted ZIP are readable without the password.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "ZIP compresses every entry on its own.",
    ),
    FeatureRecord {
        feature: F::Volumes,
        status: S::Verified,
        evidence: Some(&SPLIT_ZIP_EVIDENCE),
        pending: &[],
        note: ZIP_VOLUMES,
    },
    FeatureRecord {
        feature: F::Comments,
        status: S::Verified,
        evidence: Some(&COMMENT_EVIDENCE),
        pending: &[],
        note: "Archive comments are read, edited and written; entry comments are kept on rewrite.",
    },
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "The metadata policies in docs/zip-browser.md list what create, rewrite and extraction keep, convert or drop. AppleDouble files beside their items or under __MACOSX follow the macOS metadata choice of docs/apple-double.md.",
    ),
];

const NO_COMMENTS: &str = "The format has no comments.";
const STREAM_BUDGETS: &str =
    "Within the decoder's output, input and time budgets, with the memory its window needs.";

/// A single-file stream read and, where `$create` offers it, written by
/// `stream-rs`. A macro rather than a `const fn`, so the slices are
/// promoted to `'static` inside `RECORDS`.
macro_rules! stream {
    (
        $format:expr,
        $extensions:expr,
        $detect:expr,
        $metadata:expr,
        $test:expr,
        $create:expr,
        $comments:expr $(,)?
    ) => {
        FormatRecord {
            id: $format.id(),
            label: $format.label(),
            // The stream alone. A TAR in it has a level of its own.
            level: Level::Pro,
            matrix_row: MATRIX_ROWS[6],
            further_matrix_rows: &[],
            aliases: &[],
            extensions: $extensions,
            provider: Some(STREAM_PROVIDER),
            operations: &[
                if $format.explicit_only() {
                    not_offered(O::Detect, S::Unsupported, &[], $detect)
                } else {
                    offered(O::Detect, S::Partial, STREAM_PROVIDER, $detect)
                },
                offered(
                    O::List,
                    S::Partial,
                    STREAM_PROVIDER,
                    if $format.explicit_only() {
                        "One entry. Drop the matching suffix from the input name or append .out when the suffix differs."
                    } else {
                        "One entry, named after the compressed file without its suffix; name.tgz holds name.tar. A name stored in the stream is shown, never used."
                    },
                ),
                offered(O::Metadata, S::Partial, STREAM_PROVIDER, $metadata),
                offered(
                    O::ReadStream,
                    S::Partial,
                    STREAM_PROVIDER,
                    "Preview and Hash decode the whole stream from its start, within the preview, read and time limits.",
                ),
                offered(
                    O::RawExtract,
                    S::Partial,
                    STREAM_PROVIDER,
                    "Writes the decompressed file under the entry name, within the extraction output, read and time limits, with the decoder memory the data needs.",
                ),
                not_offered(
                    O::TransformedExport,
                    S::Unsupported,
                    &[],
                    "The decompressed file is the stream's only payload, and Extract writes it.",
                ),
                offered(O::Test, S::Partial, STREAM_PROVIDER, $test),
                $create,
                not_offered(
                    O::Rewrite,
                    S::Unsupported,
                    &[],
                    "A stream holds one file; a changed file is a new stream, made with New Archive.",
                ),
                not_offered(
                    O::Repair,
                    S::Unsupported,
                    &[],
                    "Damage is reported by kind; recovering the readable part is not offered.",
                ),
            ],
            features: &[
                feature(F::ContentEncryption, S::Unsupported, &[], "The format has no encryption."),
                feature(F::HeaderEncryption, S::Unsupported, &[], "The format has no encryption."),
                feature(F::SolidStreams, S::Unsupported, &[], "A stream compresses one file."),
                feature(F::Volumes, S::Unsupported, &[], "A stream is one file. A byte split of one, such as name.gz.001 or name.gz.aa, opens from any part as the joined file (#84, #1119), and `create --volume-size` writes one where the format is written (#1125)."),
                feature(F::Comments, S::Unsupported, &[], $comments),
                feature(
                    F::MetadataPreservation,
                    S::Partial,
                    &[],
                    "The stream policies in docs/streams.md: no name, time or permissions are stored or applied.",
                ),
            ],
            codecs: &[CodecRecord {
                id: $format.codec(),
                decode: S::Partial,
                encode: if $format.writes() { S::Partial } else { S::Unsupported },
                evidence: None,
                pending: &[],
                note: STREAM_BUDGETS,
            }],
            pending: &[],
            boundary: if $format.explicit_only() {
                "Explicit format choice in the CLI and core only. Reads one unchecked payload. Never guesses a format or opens the payload as TAR automatically."
            } else {
                "One compressed file; a stream whose decoded start is a TAR header opens as that TAR (tar-rs). Separate Outputs writes one stream per selected file (#379)."
            },
        }
    };
}

const fn cab_codec(
    id: &'static str,
    decode: S,
    encode: S,
    pending: &'static [u32],
    note: &'static str,
) -> CodecRecord {
    CodecRecord {
        id,
        decode,
        encode,
        evidence: None,
        pending,
        note,
    }
}

const fn wim_codec(id: &'static str, encode: S, note: &'static str) -> CodecRecord {
    CodecRecord {
        id,
        decode: S::Partial,
        encode,
        evidence: None,
        pending: &[],
        note,
    }
}

const fn sevenz_codec(id: &'static str, encode: S, note: &'static str) -> CodecRecord {
    CodecRecord {
        id,
        decode: S::Partial,
        encode,
        evidence: Some(&SEVENZ_EVIDENCE),
        pending: &[],
        note,
    }
}

const SEVENZ_WRITTEN: &str = "Read with any filters and AES-256. Create writes it, solid or not, encrypted or not, and a save writes it for a block it codes again, keeping one BCJ or Delta filter; 7-Zip reads the output back. Dictionaries are bounded by the memory available.";
const SEVENZ_READ_ONLY: &str = "Read only, with any filters and AES-256. A save copies a block in it as it is coded, and codes one it must split again as LZMA2.";

/// The 7z methods, filters and encryption, against archives 7-Zip wrote,
/// and ArcForge's own 7z output read back by 7-Zip (#78).
const SEVENZ_EVIDENCE: Evidence = Evidence {
    id: "7z",
    fixtures: &[
        "tests/fixtures/7zip-26.06-solid.hex",
        "tests/fixtures/7zip-26.06-independent.hex",
        "tests/fixtures/7zip-26.06-stored.hex",
        "tests/fixtures/7zip-26.06-bcj-x86.hex",
        "tests/fixtures/7zip-26.06-bcj-arm64.hex",
        "tests/fixtures/7zip-26.06-delta4.hex",
        "tests/fixtures/7zip-26.06-bcj2.hex",
        "tests/fixtures/7zip-26.04-bcj-arm.hex",
        "tests/fixtures/7zip-26.04-bcj-armt.hex",
        "tests/fixtures/7zip-26.04-bcj-ppc.hex",
        "tests/fixtures/7zip-26.04-bcj-sparc.hex",
        "tests/fixtures/7zip-26.04-bcj-ia64.hex",
        "tests/fixtures/7zip-26.04-bcj-riscv.hex",
        "tests/fixtures/7zip-26.04-bzip2.hex",
        "tests/fixtures/7zip-26.04-deflate.hex",
        "tests/fixtures/7zip-26.04-deflate64.hex",
        "tests/fixtures/7zip-26.04-ppmd.hex",
        "tests/fixtures/7zip-26.04-lzma-solid.hex",
        "tests/fixtures/7zip-26.04-aes-content.hex",
        "tests/fixtures/7zip-26.04-aes-headers.hex",
        "tests/fixtures/7zip-26.04-aes-bcj.hex",
        "tests/fixtures/sevenz-corpus.txt",
    ],
    tests: &[
        "crates/core/src/archive/provider_tests/sevenz_codecs.rs::every_filter_and_method_7zip_writes_and_arcforge_reads_extracts_to_its_source",
        "crates/core/src/archive/provider_tests/sevenz_coders.rs::every_coder_of_a_7z_block_is_read",
        "crates/core/src/archive/provider_tests/sevenz_coders.rs::a_damaged_7z_gives_an_error_and_no_other_data",
        "crates/core/src/archive/provider_tests/sevenz_coders.rs::a_method_that_is_not_read_is_named_and_the_listing_stays",
        "crates/core/src/archive/provider_tests/sevenz_coders.rs::the_memory_of_a_block_is_that_of_all_its_coders",
        "crates/core/src/archive/provider_tests/sevenz_codecs.rs::encrypted_content_lists_without_a_password_and_reads_with_the_right_one",
        "crates/core/src/archive/provider_tests/sevenz_codecs.rs::an_encrypted_header_needs_the_password_to_list_and_a_wrong_one_is_named",
        "crates/core/src/archive/provider_tests/sevenz_codecs.rs::an_encrypted_bcj_block_decrypts_then_filters",
        "crates/core/src/archive/provider_tests/sevenz_codecs.rs::created_7z_archives_round_trip_in_every_mode",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::a_solid_block_that_loses_a_file_is_coded_again_with_the_rest",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::what_stays_of_a_block_with_other_coders_is_coded_again",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::a_block_that_keeps_its_files_is_copied_as_it_is_coded",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::files_from_disk_are_added_and_replace_files_of_a_solid_block",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::an_encrypted_7z_keeps_its_encryption_and_new_files_take_its_password",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::an_encrypted_header_stays_encrypted_after_a_save",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::a_header_record_arcforge_does_not_keep_turns_editing_off",
        "crates/core/src/archive/provider_tests/sevenz_edits.rs::a_canceled_or_failed_save_leaves_the_source_and_no_stage",
    ],
    cases: &["7z/"],
};

const TAR_CREATE_USTAR: OperationRecord = offered(
    O::Create,
    S::Partial,
    TAR_PROVIDER,
    "Files, folders and symbolic links, never followed, raw or in gzip, zlib, bzip2, XZ, Zstandard, Brotli or lzip, with permissions. USTAR holds names up to 255 bytes split at a folder (100 without one), link targets up to 100 bytes, files under 8 GiB and modification times in whole seconds from 1970 to 2242; anything else is refused before a file is chosen. Owners are written as 0. The stage is read back, member by member and through the stream's own check, before it is published.",
);
const TAR_CREATE_PAX: OperationRecord = offered(
    O::Create,
    S::Partial,
    TAR_PROVIDER,
    "Files, folders and symbolic links, never followed, raw or in gzip, zlib, bzip2, XZ, Zstandard, Brotli or lzip, with permissions. PAX holds any name, link target and size; a member gets an extended header only for what USTAR cannot hold, and keeps its modification time to the nanosecond there and in whole seconds otherwise. Owners are written as 0. The stage is read back, member by member and through the stream's own check, before it is published.",
);
const TAR_CREATE_GNU: OperationRecord = offered(
    O::Create,
    S::Partial,
    TAR_PROVIDER,
    "Files, folders and symbolic links, never followed, raw or in gzip, zlib, bzip2, XZ, Zstandard, Brotli or lzip, with permissions. GNU holds any name, link target and size, through long-name and long-link records and base-256 numbers, and modification times in whole seconds. Owners are written as 0. The stage is read back, member by member and through the stream's own check, before it is published.",
);

/// The rewrite of a TAR variant, with how a renamed member stores its name.
macro_rules! tar_rewrite {
    ($names:expr) => {
        offered(
            O::Rewrite,
            S::Partial,
            TAR_PROVIDER,
            concat!(
                "Delete and rename, saved as a new file or in place. Every kept member's header records and data are copied as they are read and checked against the listing, global headers included; ",
                $names,
                " Hard links follow a renamed file, and deleting a member a kept hard link names is refused. A compressed TAR must pass its stream's check and is compressed again in the same format, keeping what its header records where the writer can; the review lists every other change to the stream and the desktop asks before saving. The stage is read back before it is published. Adding files, and saving a damaged TAR, a TAR in a stream ArcForge does not write or one with trailing data, are not offered.",
            ),
        )
    };
}
const TAR_REWRITE_USTAR: OperationRecord = tar_rewrite!(
    "a new name must fit the member's header: 255 bytes split at a folder (231 in a star header, 100 in a Seventh Edition one), and a hard link's target 100 bytes."
);
const TAR_REWRITE_PAX: OperationRecord = tar_rewrite!(
    "a renamed member takes any name, in its header fields or a PAX path record in its last extended header."
);
const TAR_REWRITE_GNU: OperationRecord =
    tar_rewrite!("a renamed member takes any name, in its header or a GNU long-name record.");

/// A TAR variant read by `tar-rs`, raw or inside any stream `stream-rs`
/// decodes.
macro_rules! tar {
    (
        $variant:expr,
        $aliases:expr,
        $extensions:expr,
        $detect:expr,
        $create:expr,
        $rewrite:expr $(,)?
    ) => {
        FormatRecord {
            id: $variant.id(),
            label: $variant.label(),
            // Raw, or in gzip or XZ: see `level::tar_level`.
            level: Level::Free,
            matrix_row: MATRIX_ROWS[5],
            further_matrix_rows: &[],
            aliases: $aliases,
            extensions: $extensions,
            provider: Some(TAR_PROVIDER),
            operations: &[
                offered(O::Detect, S::Partial, TAR_PROVIDER, $detect),
                offered(
                    O::List,
                    S::Partial,
                    TAR_PROVIDER,
                    "Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled, and a large member index and large sparse maps move to a private folder of the session. PAX headers of any size are read as they stream in. A raw TAR is listed by its headers alone, apart from `._` members that start like AppleDouble, which are read to check that they hold only macOS metadata; a compressed TAR is decoded once, start to end, with no decoded copy on disk. A TAR damaged after its first member lists the members before the damage, with a warning and editing off. Leading ./ is not part of a name; the archive's own ./ folder is not an entry.",
                ),
                offered(
                    O::Metadata,
                    S::Partial,
                    TAR_PROVIDER,
                    "Names from PAX, GNU long-name and USTAR fields; mode, owner and group names and IDs, modification time with its fraction, PAX access and change times, device numbers, sparse maps, extended attributes, ACLs and other PAX records, shown in Info.",
                ),
                offered(
                    O::ReadStream,
                    S::Partial,
                    TAR_PROVIDER,
                    "Preview and Hash read the member; in a compressed TAR, the stream is decoded from its start to the member, within the preview's read and time limits, and a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed.",
                ),
                offered(
                    O::RawExtract,
                    S::Partial,
                    TAR_PROVIDER,
                    "Files, folders, symbolic links and hard links in any order, through the shared placement, link and collision policy; a hard link to a symbolic link is that link, and a path appended again is extracted from its latest member. Sparse files keep their holes on APFS and the common Linux file systems, where these need no free space, and are written with zeros elsewhere. A compressed TAR is decoded once after the listing, up to the last selected member; afc extract of the whole archive into a new folder writes each member as the archive is read, with no listing first. Devices, FIFOs, members with no file to create and hard links to nothing are skipped and reported. AppleDouble members (._name) from macOS tar follow the macOS metadata choice of docs/apple-double.md, as in every format: macOS applies them by default as the extended attributes, Finder info and resource fork of the item they describe and writes no ._ file, other systems leave them out by default, and any system can keep them as ordinary ._ files; the review and report name each one.",
                ),
                not_offered(
                    O::TransformedExport,
                    S::Unsupported,
                    &[],
                    "TAR stores each member's bytes as they are; there is no decoded representation to export.",
                ),
                offered(
                    O::Test,
                    S::Partial,
                    TAR_PROVIDER,
                    "Reads every member and checks headers, sizes and sparse maps. Members are verified only by a compressed stream's own check, which the test reads to its end; raw TAR records no data check, so its members are reported unverified. Damage after the last complete member fails the test of the whole archive.",
                ),
                $create,
                $rewrite,
                not_offered(
                    O::Repair,
                    S::Unsupported,
                    &[],
                    "Damage is reported; writing a repaired archive is not offered.",
                ),
            ],
            features: &[
                feature(F::ContentEncryption, S::Unsupported, &[], "TAR has no encryption."),
                feature(F::HeaderEncryption, S::Unsupported, &[], "TAR has no encryption."),
                feature(
                    F::SolidStreams,
                    S::Partial,
                    &[],
                    "A compressed TAR is one stream: members asked for in archive order are read in one pass, and a member before the current one decodes the stream again from its start. A folder or link an extraction announced is checked as the stream passes its header, so asking for it later decodes nothing again.",
                ),
                feature(
                    F::Volumes,
                    S::Partial,
                    &[],
                    "The volumes of tar --multi-volume open from any of them, raw, in the GNU and PAX layouts. The others are found by the number in the file name, and a missing one is named. They are joined in a private copy, and not written.",
                ),
                feature(
                    F::Comments,
                    S::Unsupported,
                    &[],
                    "TAR has no comments; a PAX comment record is shown with the other PAX records.",
                ),
                feature(
                    F::MetadataPreservation,
                    S::Partial,
                    &[],
                    "The TAR policies in docs/tar.md list what extraction applies and what stays in the archive.",
                ),
            ],
            codecs: &[
                tar_codec("stored", S::Partial, "No compression around the TAR."),
                tar_codec("deflate", S::Partial, "gzip or zlib around the TAR, at their stream levels."),
                tar_codec("bzip2", S::Partial, "bzip2 around the TAR, at its stream levels."),
                tar_codec("lzma2", S::Partial, "XZ around the TAR, at its stream presets."),
                tar_codec("lzma", S::Partial, "lzip around the TAR; .tar.lzma is read only."),
                tar_codec("zstd", S::Partial, "Zstandard around the TAR, at its stream levels. A save writes level 1, and its review names a window that changes."),
                tar_codec("brotli", S::Partial, "Brotli around the TAR, at its stream levels."),
                tar_codec("lz4", S::Unsupported, "LZ4 around the TAR is read only."),
                tar_codec("lzo", S::Unsupported, "lzop around the TAR is read only."),
                tar_codec("lzss", S::Unsupported, "SZDD around the TAR is read only."),
                tar_codec("lzw", S::Unsupported, "Unix compress around the TAR is read only."),
            ],
            pending: &[],
            boundary: "A TAR with a compressed stream around it. GNU multivolume sets, star's other extensions and devices are listed, never created.",
        }
    };
}

const fn tar_codec(id: &'static str, encode: S, note: &'static str) -> CodecRecord {
    CodecRecord {
        id,
        decode: S::Partial,
        encode,
        evidence: None,
        pending: &[],
        note,
    }
}

const PACKAGE_LIST: &str = "Every member in one pass, with no entry, metadata, read or time limit: opening shows how much of the file it has read and stops when canceled. Lengths, offsets, alignment and counts are checked before they are used, and a file damaged after its first member lists what comes before the damage, with a warning.";
const PACKAGE_READ: &str = "Preview and Hash read the member. In a compressed part, the part is decoded from its start to the member, within the preview's read and time limits; a member whose earlier data is over the automatic preview's budget waits for Load Preview. Hash gives the SHA-256 of a member the archive records no check for, marked unconfirmed.";
const PACKAGE_EXTRACT: &str = "Files, folders, symbolic links and hard links, through the shared placement, link and collision policy; a path outside the destination is left out and two entries with one path stay two entries. In a DEB, an RPM and a CPIO that starts Linux, a link to an absolute path is written as a relative link to the same place in the destination. Each compressed part is decoded once. Device files, FIFOs and entries without their data are skipped and reported. Package scripts are written as text files and nothing runs them.";
const PACKAGE_CREATE: &str = "Read only: a package is made by its system's own tools, which fill in what its package manager checks.";
const PACKAGE_REWRITE: &str = "Read only: a changed package would no longer match its signature and its package manager's checks.";
const ARCHIVE_CREATE: &str =
    "Read only: TAR, which ArcForge writes, holds the same files with more of their metadata.";
const ARCHIVE_REWRITE: &str = "Read only.";

/// An archive or a package that `package` reads. A macro for the same
/// reason as `stream!`.
macro_rules! package {
    (
        $format:expr,
        $provider:expr,
        $aliases:expr,
        $extensions:expr,
        detect: $detect:expr,
        metadata: $metadata:expr,
        test: $test:expr,
        create: $create:expr,
        rewrite: $rewrite:expr,
        streams: $solid:expr,
        comments: $comments:expr,
        codecs: $codecs:expr,
        boundary: $boundary:expr $(,)?
    ) => {
        FormatRecord {
            id: $format.id(),
            label: $format.label(),
            level: Level::Pro,
            matrix_row: MATRIX_ROWS[8],
            further_matrix_rows: &[],
            aliases: $aliases,
            extensions: $extensions,
            provider: Some($provider),
            operations: &[
                offered(O::Detect, S::Partial, $provider, $detect),
                offered(O::List, S::Partial, $provider, match $format {
                    PackageFormat::Aar => "One pass checks the headers and ranges under the operation limits. A malformed or cut archive fails to open.",
                    _ => PACKAGE_LIST,
                }),
                offered(O::Metadata, S::Partial, $provider, $metadata),
                offered(O::ReadStream, S::Partial, $provider, PACKAGE_READ),
                offered(O::RawExtract, S::Partial, $provider, PACKAGE_EXTRACT),
                not_offered(
                    O::TransformedExport,
                    S::Unsupported,
                    &[],
                    "The members are files already; there is no decoded representation to export.",
                ),
                offered(O::Test, S::Partial, $provider, $test),
                not_offered(O::Create, S::Unsupported, &[], $create),
                not_offered(O::Rewrite, S::Unsupported, &[], $rewrite),
                not_offered(
                    O::Repair,
                    S::Unsupported,
                    &[],
                    "Damage is reported; writing a repaired file is not offered.",
                ),
            ],
            features: &[
                feature(F::ContentEncryption, S::Unsupported, &[], package_encryption($format)),
                feature(F::HeaderEncryption, S::Unsupported, &[], package_encryption($format)),
                feature(F::SolidStreams, if $format.solid() { S::Partial } else { S::Unsupported }, &[], $solid),
                feature(
                    F::Volumes,
                    S::Unsupported,
                    &[],
                    "The format is one file. A byte split of one opens from any part as the joined file (#84).",
                ),
                feature(F::Comments, S::Unsupported, &[], $comments),
                feature(
                    F::MetadataPreservation,
                    S::Partial,
                    &[],
                    "Files get their modification times and permissions, as for TAR. Owners, capabilities, extended attributes and the set-ID and sticky bits are shown or named and never applied; docs/packages.md lists them.",
                ),
            ],
            codecs: $codecs,
            pending: &[],
            boundary: $boundary,
        }
    };
}

const fn package_encryption(format: PackageFormat) -> &'static str {
    match format {
        PackageFormat::Aar => "Encrypted Apple Archives are unsupported.",
        _ => "The format has no encryption.",
    }
}

const fn package_codec(id: &'static str, note: &'static str) -> CodecRecord {
    CodecRecord {
        id,
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note,
    }
}

const PARTITION_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        DISK_PROVIDER,
        "Inspect supported table headers. Raw disk is an explicit choice on a recognized image.",
    ),
    offered(
        O::List,
        S::Partial,
        DISK_PROVIDER,
        "List only the data partitions, or one complete disk in the raw view.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        DISK_PROVIDER,
        "Record the original slot, sector size, type and byte range for each partition.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        DISK_PROVIDER,
        "Read and hash bytes inside the selected range.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        DISK_PROVIDER,
        "Copy a range to a regular file. Do not mount or write the disk.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "Each entry is an original byte range.",
    ),
    offered(
        O::Test,
        S::Partial,
        DISK_PROVIDER,
        "Check geometry and both GPT tables. No data checksums are implied.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const DISK_RANGES: &[CodecRecord] = &[package_codec(
    "stored",
    "Exact ranges in the table or disk view.",
)];

const fn partition(
    level: Level,
    id: &'static str,
    label: &'static str,
    extensions: &'static [&'static str],
    boundary: &'static str,
) -> FormatRecord {
    FormatRecord {
        id,
        label,
        level,
        matrix_row: MATRIX_ROWS[24],
        further_matrix_rows: &[],
        aliases: &[],
        extensions,
        provider: Some(DISK_PROVIDER),
        operations: PARTITION_OPERATIONS,
        features: OBJECT_FEATURES,
        codecs: DISK_RANGES,
        pending: &[],
        boundary,
    }
}

const DMG_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Partial,
        &[],
        "Images encrypted with AES-128 or AES-256 open with their password, which the key in the header checks. An image that only a certificate opens is refused. ArcForge does not write encrypted images.",
    ),
    feature(
        F::HeaderEncryption,
        S::Partial,
        &[],
        "The whole image is encrypted, so nothing in it is listed without the password.",
    ),
    OBJECT_FEATURES[2],
    OBJECT_FEATURES[3],
    OBJECT_FEATURES[4],
    OBJECT_FEATURES[5],
];

const IMAGE_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        DISK_PROVIDER,
        "Inspect the header and, for VHD, the final sector.",
    ),
    offered(
        O::List,
        S::Partial,
        DISK_PROVIDER,
        "Show a single logical disk after validating the block map.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        DISK_PROVIDER,
        "Show logical length and allocated data bytes.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        DISK_PROVIDER,
        "Read the mapped sectors and return zeros for holes.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        DISK_PROVIDER,
        "Export the disk bytes or open them as a partition table or filesystem.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "The entry already represents the guest disk.",
    ),
    offered(
        O::Test,
        S::Partial,
        DISK_PROVIDER,
        "Check block references. The format does not supply a checksum for the whole guest.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const PACKED_RANGES: &[CodecRecord] = &[
    DISK_RANGES[0],
    package_codec("deflate", "Clusters or grains compressed with zlib."),
];

const fn image(
    level: Level,
    id: &'static str,
    label: &'static str,
    extensions: &'static [&'static str],
    boundary: &'static str,
) -> FormatRecord {
    FormatRecord {
        matrix_row: MATRIX_ROWS[25],
        operations: IMAGE_OPERATIONS,
        ..partition(level, id, label, extensions, boundary)
    }
}

/// The operations on a volume, with what Test checks.
const fn volume_operations(test: &'static str) -> [OperationRecord; 10] {
    [
        offered(
            O::Detect,
            S::Partial,
            DISK_PROVIDER,
            "Read boot data or a superblock inside the selected window.",
        ),
        offered(
            O::List,
            S::Partial,
            DISK_PROVIDER,
            "List files and folders, and on NTFS and the file systems of Unix also links and special files. An item that cannot be read is marked.",
        ),
        offered(
            O::Metadata,
            S::Partial,
            DISK_PROVIDER,
            "Report the entry location, logical length, file attributes and modification time where available.",
        ),
        offered(
            O::ReadStream,
            S::Partial,
            DISK_PROVIDER,
            "Follow allocated ranges and produce zeros for logical holes within the output limit.",
        ),
        offered(
            O::RawExtract,
            S::Partial,
            DISK_PROVIDER,
            "Use the common extraction plan and link policy. Keep device nodes and privileged modes off the host.",
        ),
        not_offered(
            O::TransformedExport,
            S::Unsupported,
            &[],
            "Read the original file contents.",
        ),
        offered(O::Test, S::Partial, DISK_PROVIDER, test),
        not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
        not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
        not_offered(O::Repair, S::Unsupported, &[], REPAIR),
    ]
}

const VOLUME_OPERATIONS: &[OperationRecord] = &volume_operations(
    "Validate referenced metadata and allocation. File contents have no independent checksum.",
);
const BTRFS_OPERATIONS: &[OperationRecord] = &volume_operations(
    "Validate referenced metadata and check the data with the checksums of the volume, but for files that have none.",
);

const COMPRESSED_VOLUME_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        DISK_PROVIDER,
        "Read the volume header inside a file or partition.",
    ),
    offered(
        O::List,
        S::Partial,
        DISK_PROVIDER,
        "Read directories and inode references without mounting the volume.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        DISK_PROVIDER,
        "Show modes and ownership as information. Keep special records visible.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        DISK_PROVIDER,
        "Decode the selected file and account for shared fragments.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        DISK_PROVIDER,
        "Use the common link policy. Skip device nodes, sockets and FIFOs. Leave privileged modes alone.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "Read the original file bytes.",
    ),
    offered(
        O::Test,
        S::Partial,
        DISK_PROVIDER,
        "Check table and block ranges and zlib checksums. Stored SquashFS data has no checksum.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];
/// The operations on an HFS+ or APFS volume, with what Test checks.
const fn apple_volume_operations(test: &'static str) -> [OperationRecord; 10] {
    [
        offered(
            O::Detect,
            S::Partial,
            DISK_PROVIDER,
            "Read the HFS+ volume header or the APFS container superblock inside a file or partition.",
        ),
        offered(
            O::List,
            S::Partial,
            DISK_PROVIDER,
            "Read the catalog or the file-system tree without mounting. Show hard links as the file behind them, and each APFS volume of several as a folder.",
        ),
        offered(
            O::Metadata,
            S::Partial,
            DISK_PROVIDER,
            "Show modes, ownership and modification times. Keep resource forks, Finder info and extended attributes in a `._name` AppleDouble member beside the item.",
        ),
        offered(
            O::ReadStream,
            S::Partial,
            DISK_PROVIDER,
            "Follow extents, overflow extents and holes, and decode Apple file compression.",
        ),
        offered(
            O::RawExtract,
            S::Partial,
            DISK_PROVIDER,
            "Use the common extraction plan. On macOS a file's AppleDouble member becomes its own resource fork and attributes.",
        ),
        not_offered(
            O::TransformedExport,
            S::Unsupported,
            &[],
            "Read the original file contents.",
        ),
        offered(O::Test, S::Partial, DISK_PROVIDER, test),
        not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
        not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
        not_offered(O::Repair, S::Unsupported, &[], REPAIR),
    ]
}

const APPLE_VOLUME_OPERATIONS: &[OperationRecord] = &apple_volume_operations(
    "Check B-tree nodes and counts, link counts, and that every extent is in allocated blocks that no other fork uses. File contents have no checksum.",
);

/// APFS has no allocation bitmap that ArcForge reads, and clones share
/// extents, so Test checks its objects rather than its extents.
const APFS_OPERATIONS: &[OperationRecord] = &apple_volume_operations(
    "Check object checksums, B-tree nodes and counts, and link counts. Extent allocation is not checked, and file contents have no checksum.",
);

const SNAPSHOT_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        DISK_PROVIDER,
        "Offered in Open As when a volume of the APFS container has snapshots.",
    ),
    offered(
        O::List,
        S::Partial,
        DISK_PROVIDER,
        "One image for each snapshot, in a folder for each volume of several.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        DISK_PROVIDER,
        "Report the volume, the snapshot's name and transaction, and when it was made.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        DISK_PROVIDER,
        "Read the container's blocks, with superblocks that name this volume and snapshot alone.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        DISK_PROVIDER,
        "Write an image that macOS mounts with the files of the snapshot.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "Open the snapshot to read its files.",
    ),
    offered(
        O::Test,
        S::Partial,
        DISK_PROVIDER,
        "Check the snapshot records and superblocks. Test an opened snapshot to check its files.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const OPTICAL_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        DISK_PROVIDER,
        "Read the volume descriptors from byte 32768, also behind a hybrid image's partition table.",
    ),
    offered(
        O::List,
        S::Partial,
        DISK_PROVIDER,
        "Read one directory tree without mounting the image.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        DISK_PROVIDER,
        "Show recorded modes, owners and modification times as information.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        DISK_PROVIDER,
        "Follow file extents, logical zeros and zisofs blocks.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        DISK_PROVIDER,
        "Use the common link policy. Skip device nodes, sockets and FIFOs. Leave privileged modes alone.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "Read the original file bytes.",
    ),
    offered(
        O::Test,
        S::Partial,
        DISK_PROVIDER,
        "Check descriptor tags, CRCs and extent ranges. File contents have no checksum.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const HFS_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        DISK_PROVIDER,
        "Read the master directory block inside a file or partition.",
    ),
    offered(
        O::List,
        S::Partial,
        DISK_PROVIDER,
        "Read the catalog without mounting. Show Mac OS Roman names as stored, with a slash as a colon.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        DISK_PROVIDER,
        "Show local modification times, type and creator codes and the locked flag. Keep resource forks and Finder info in a `._name` AppleDouble member beside the item.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        DISK_PROVIDER,
        "Follow extents and overflow extents.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        DISK_PROVIDER,
        "Use the common extraction plan. On macOS a file's AppleDouble member becomes its own resource fork and Finder info.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "Read the original file contents.",
    ),
    offered(
        O::Test,
        S::Partial,
        DISK_PROVIDER,
        "Check B-tree nodes and counts, folder valences, the volume's file and folder counts, and that every extent is in allocated blocks that no other fork uses. File contents have no checksum.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const APPLE_CODECS: &[CodecRecord] = &[
    package_codec(
        "stored",
        "File data in extents, and zeros for the holes of an APFS file.",
    ),
    package_codec(
        "deflate",
        "Apple file compression with zlib, in the attribute or in resource fork chunks.",
    ),
    package_codec("lzfse", "Apple file compression with LZVN or LZFSE."),
];

const NTFS_CODECS: &[CodecRecord] = &[
    package_codec("stored", "Clusters of the volume, and zeros for holes."),
    package_codec("lznt1", "Files that NTFS compresses, in units of clusters."),
    package_codec(
        "xpress",
        "Files that Windows compressed in chunks of 4, 8 or 16 KiB.",
    ),
    package_codec("lzx", "Files that Windows compressed in chunks of 32 KiB."),
];
const VOLUME_RANGES: &[CodecRecord] = &[package_codec(
    "stored",
    "File data from a volume, including logical zeros where supported.",
)];

const BTRFS_CODECS: &[CodecRecord] = &[
    package_codec(
        "stored",
        "Data that is not compressed, small files in the metadata, and logical zeros.",
    ),
    package_codec("deflate", "Extents that are compressed with zlib."),
    package_codec("lzo", "LZO1X, a sector at a time."),
    package_codec("zstd", "Zstandard frames."),
];

const DISC_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        DISK_PROVIDER,
        "Read the NRG footer, the MDS or ISZ signature, or the commands of a CUE sheet.",
    ),
    offered(
        O::List,
        S::Partial,
        DISK_PROVIDER,
        "List one file per track: a data track as its 2048-byte sectors, a Mode 2 Form 2 track as its 2324-byte sectors, audio as WAV or AIFF.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        DISK_PROVIDER,
        "Show each track's mode, start sector on the disc, sector count, pregap and file.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        DISK_PROVIDER,
        "Read sectors in place without their headers and subchannel bytes. Decode ISZ one chunk at a time.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        DISK_PROVIDER,
        "Export a track file or open a data track as its file system.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "A track file already holds the track's user data.",
    ),
    offered(
        O::Test,
        S::Partial,
        DISK_PROVIDER,
        "Check the sync, address and EDC of raw data sectors and the zlib or bzip2 checks of ISZ chunks. Audio and 2048-byte sectors have no checksum.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

/// Disc descriptors and split images resolve files beside the selected one.
const SIDECAR_FEATURES: &[FeatureRecord] = &[
    OBJECT_FEATURES[0],
    OBJECT_FEATURES[1],
    OBJECT_FEATURES[2],
    feature(
        F::Volumes,
        S::Partial,
        &[],
        "Read the files that a descriptor, a segment table or the image itself names, beside the selected file.",
    ),
    OBJECT_FEATURES[4],
    OBJECT_FEATURES[5],
];

/// A volume group, or a volume over several devices, on partitions of one disk.
const PARTITION_SET_FEATURES: &[FeatureRecord] = &[
    OBJECT_FEATURES[0],
    OBJECT_FEATURES[1],
    OBJECT_FEATURES[2],
    feature(
        F::Volumes,
        S::Partial,
        &[],
        "Read the other partitions of the same disk image that belong to it.",
    ),
    OBJECT_FEATURES[4],
    OBJECT_FEATURES[5],
];

const DISC_SECTORS: &[CodecRecord] = &[package_codec("stored", "Track sectors read in place.")];

const fn disc(
    id: &'static str,
    label: &'static str,
    extensions: &'static [&'static str],
    boundary: &'static str,
) -> FormatRecord {
    FormatRecord {
        matrix_row: MATRIX_ROWS[23],
        operations: DISC_OPERATIONS,
        codecs: DISC_SECTORS,
        ..partition(Level::Ultimate, id, label, extensions, boundary)
    }
}

const fn volume(
    level: Level,
    id: &'static str,
    label: &'static str,
    row: usize,
    extensions: &'static [&'static str],
    boundary: &'static str,
) -> FormatRecord {
    FormatRecord {
        matrix_row: MATRIX_ROWS[row],
        operations: VOLUME_OPERATIONS,
        codecs: VOLUME_RANGES,
        ..partition(level, id, label, extensions, boundary)
    }
}

const FIRMWARE_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        OBJECT_PROVIDER,
        "Inspect the content even without a filename extension.",
    ),
    offered(
        O::List,
        S::Partial,
        OBJECT_PROVIDER,
        "Separate original records from decoded content. Unknown types stay visible as raw entries with a warning.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        OBJECT_PROVIDER,
        "Entry IDs, record type, source positions and transformations. No signature validation.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        OBJECT_PROVIDER,
        "Read or hash individual views without executing their content.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        OBJECT_PROVIDER,
        "Copy original records or sections without changing their bytes.",
    ),
    offered(
        O::TransformedExport,
        S::Partial,
        OBJECT_PROVIDER,
        "Export decoded data under separate paths without writing gaps.",
    ),
    offered(
        O::Test,
        S::Partial,
        OBJECT_PROVIDER,
        "Check structure, ranges, and recorded checksums when present. Reading the data does not authenticate it.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const MAIL_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        MAIL_PROVIDER,
        "A header block with a field only mail has, a mailbox From line followed by a header, or the signature of a TNEF stream or a message base of The Bat!. A .eml, .mht or .mbox name opens a file whose first line is a header field.",
    ),
    offered(
        O::List,
        S::Partial,
        MAIL_PROVIDER,
        "Every part of every message, numbered as IMAP numbers them. An attached message and each message of a mailbox are a raw .eml beside a folder of their parts. Names come from the part, or from the type when it has none, and are numbered when they repeat.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        MAIL_PROVIDER,
        "Content type, charset, transfer encoding, disposition, stored name, Content-ID, Content-Location and positions; sender, recipients, date, subject and Message-ID of each message. No signature is checked.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        MAIL_PROVIDER,
        "Decode base64, quoted-printable and x-uuencode while reading. Nothing is rendered or fetched.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        MAIL_PROVIDER,
        "Write each part's decoded bytes and each attached message as stored.",
    ),
    not_offered(
        O::TransformedExport,
        S::Unsupported,
        &[],
        "Parts are exported as their transfer encoding decodes them; no other conversion.",
    ),
    offered(
        O::Test,
        S::Partial,
        MAIL_PROVIDER,
        "Read every part to its end. TNEF attribute checksums are checked on open; MIME has no checksums.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const MAIL_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "S/MIME and PGP parts are listed as stored; nothing is decrypted.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "Mail has no header password.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each part is read on its own.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A single file."),
    feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extraction keeps the part names and data. The date of the message can be restored as the time of the files.",
    ),
];

/// The operations of the layouts of an Outlook store. The names of folders in
/// the ANSI layout have no encoding, so the note on the list differs. A macro
/// for the same reason as `stream!`.
macro_rules! outlook_operations {
    ($list:literal) => {
        &[
            offered(
                O::Detect,
                S::Partial,
                OUTLOOK_PROVIDER,
                "The signature, the kind and the version in the header. The extension does not matter.",
            ),
            offered(O::List, S::Partial, OUTLOOK_PROVIDER, $list),
            offered(
                O::Metadata,
                S::Partial,
                OUTLOOK_PROVIDER,
                "Sender, recipients, subject, times and class of an item, type and Content-ID of an attachment, and the layout, encoding and password of the file. The user can choose how text without a recorded encoding is read.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                OUTLOOK_PROVIDER,
                "Decode the blocks of a text or an attachment while reading. Nothing is rendered or fetched, and links are text.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                OUTLOOK_PROVIDER,
                "Write HTML and attachments as stored, RTF unpacked, text as UTF-8, and the properties of contacts, meetings and drafts as a text file. HTML or text that the store has only inside the RTF is taken out of it.",
            ),
            offered(
                O::TransformedExport,
                S::Partial,
                OUTLOOK_PROVIDER,
                "Build an EML file of a message from its headers, texts and attachments. It is not the message as it was received.",
            ),
            offered(
                O::Test,
                S::Partial,
                OUTLOOK_PROVIDER,
                "Read every part to its end. The CRC-32 of each page and block and the recorded sizes are compared. The format has no checksum of a whole message.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ]
    };
}

const OUTLOOK_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "An Outlook password does not encrypt the file, so ArcForge does not ask for it and says that the file has one. The two encodings of the format need no key and are read. S/MIME messages are listed as stored. A file that Windows Information Protection encrypts is refused by name.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The lists have no encryption of their own.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each part is read on its own.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A single file."),
    feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extraction keeps the names of folders and parts and the data. The date of a message can be restored as the time of its files.",
    ),
];

const OUTLOOK_STORED: CodecRecord = package_codec(
    "stored",
    "Blocks without encoding, and with the two encodings of the format.",
);
const OUTLOOK_RTF: CodecRecord = package_codec(
    "LZFu",
    "The RTF of a message, with its recorded size and CRC-32.",
);
const OUTLOOK_CODECS: &[CodecRecord] = &[OUTLOOK_STORED, OUTLOOK_RTF];

const MAC_OPERATIONS: &[OperationRecord] = &[
    offered(
        O::Detect,
        S::Partial,
        MAC_PROVIDER,
        "The BinHex line, the signature of AppleSingle and AppleDouble, or the header checksum of MacBinary II and III. MacBinary I has neither, so its header must follow every rule and both forks must fit the file. A .hqx name opens BinHex text without its line.",
    ),
    offered(
        O::List,
        S::Partial,
        MAC_PROVIDER,
        "The one file under its stored name, and a ._name item with its resource fork and Finder information when it has any.",
    ),
    offered(
        O::Metadata,
        S::Partial,
        MAC_PROVIDER,
        "Type, creator, Finder flags, dates, comment, and the locked and protected marks, as far as the format keeps them.",
    ),
    offered(
        O::ReadStream,
        S::Partial,
        MAC_PROVIDER,
        "Read the forks where they are. Decode BinHex while reading.",
    ),
    offered(
        O::RawExtract,
        S::Partial,
        MAC_PROVIDER,
        "Write the data fork. The resource fork and the Finder information follow the choice for macOS metadata.",
    ),
    not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
    offered(
        O::Test,
        S::Partial,
        MAC_PROVIDER,
        "Read both forks to their end. BinHex has a CRC for each; the other formats have no checksum for the forks.",
    ),
    not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
    not_offered(O::Repair, S::Unsupported, &[], REPAIR),
];

const MAC_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "These formats have no encryption.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "These formats have no encryption.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "One file. BinHex decodes past the data fork to read the resource fork.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A single file."),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "A Finder comment is shown in the inspector. It cannot be edited, and it is not written to the extracted file.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "On macOS, extraction gives the file its resource fork and Finder information. Elsewhere they can be kept as a ._name file. Modification times can be restored, and those without a time zone are taken for the local time of this computer.",
    ),
];

const MIME_CODECS: &[CodecRecord] = &[
    package_codec(
        "stored",
        "7bit, 8bit and binary parts, and attached messages, as stored.",
    ),
    package_codec(
        "base64",
        "Characters outside the alphabet are skipped, as RFC 2045 says.",
    ),
    package_codec(
        "quoted-printable",
        "Codes, soft line breaks and trailing blanks as RFC 2045 decodes them; line breaks stay as stored.",
    ),
    package_codec(
        "x-uuencode",
        "The lines between begin and end, as Python's email package reads them.",
    ),
];

const LHA_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "LHA has no encryption.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "LHA has no encryption.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each member is compressed on its own.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A single file."),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The comment of a file is shown in the inspector, in the encoding of its name. It cannot be edited. LHA has no comment for the archive.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Files get their modification times and permissions, as for TAR. Owners are shown and never applied. On macOS, extraction gives a file of MacLHA its resource fork and Finder information; elsewhere they can be kept as a ._name file.",
    ),
];

const CHM_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "The format has no encryption.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The format has no encryption.",
    ),
    feature(
        F::SolidStreams,
        S::Partial,
        &[],
        "All compressed files share one LZX stream, which starts anew at fixed points. Damage affects the files up to the next one.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A help file is one file."),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The format has no comments.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extraction keeps the paths and the data, which is all that the format has.",
    ),
];

const ARJ_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Partial,
        &[],
        "A garbled (encrypted) file is read with the password given once for the session. ARJ has no value to check a password with, so a wrong one shows as a file that does not match its CRC-32. A file encrypted with GOST is named and not read.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "ARJ headers are never encrypted.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is compressed on its own.",
    ),
    feature(
        F::Volumes,
        S::Partial,
        &[],
        "Sets named .arj, .a01 to .a99, then .100, opened from any volume. A split file is joined, and each part is compared with its CRC-32. A volume that is missing or of another set is named, and the files that do not need it are read. Volumes are not written.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The comments of the archive and of its files are shown, as text when they are ASCII or UTF-8 and as bytes otherwise. They cannot be edited.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Files get their modification times and, from Unix programs, permissions, as for TAR. DOS times have no time zone and are taken for the local time of this computer. DOS attributes are shown.",
    ),
];

const ACE_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Partial,
        &[],
        "A file with a password is read with the one given once for the session. ACE has no value to check a password with, so a wrong one shows as a file that does not match its CRC-32.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "ACE headers are never encrypted.",
    ),
    feature(
        F::SolidStreams,
        S::Partial,
        &[],
        "Read. When a file in front is damaged, the later ones are still tried, and the CRC-32 of each says whether it is right.",
    ),
    feature(
        F::Volumes,
        S::Partial,
        &[],
        "Sets named .ace, .c00 to .c99, then .100, opened from any volume. A volume that is missing or of another set is named, and the files that do not need it are read. Volumes are not written.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The comments of the archive and of its files are shown, as text when they are ASCII or UTF-8 and as bytes otherwise. They cannot be edited.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extraction keeps the paths and the data. Times can be restored. They have no time zone and are taken for the local time of this computer. DOS attributes are shown.",
    ),
];

const ARC_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Partial,
        &[],
        "The archive does not say which files have a password. A file that does not match its CRC-16 is reported as damaged or with a password, and the password can be given then or when the archive opens.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "ARC headers are never encrypted.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is compressed on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "An ARC archive is one file.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The comments that PKPAK and PAK add are shown, as text when they are ASCII or UTF-8 and as bytes otherwise. They cannot be edited.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extraction keeps the paths and the data. Times can be restored. They have no time zone and are taken for the local time of this computer. The format has no attributes.",
    ),
];

const INSTALLSHIELD_CAB_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "A file with unknown flags can be encrypted. It is named and not read, and no sample of one was found.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "No encryption of the list is known.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is compressed on its own.",
    ),
    feature(
        F::Volumes,
        S::Partial,
        &[],
        "A set opens from data1.hdr or from any of its volumes, in a folder or inside another archive, and a file that goes on in the next volume reads as one. A missing file of the set is named, and it can be chosen with Choose File… or `--sidecar`.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The format has no comments.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Times can be restored. They have no time zone and are taken for the local time of this computer. DOS attributes are shown.",
    ),
];

const INSTALLSHIELD_Z_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "No encryption is known in this format.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "No encryption is known in this format.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is compressed on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "An archive in several volumes is refused by name, from any of its files. No sample of one was found.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The format has no comments.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Times can be restored. They have no time zone and are taken for the local time of this computer. DOS attributes are shown.",
    ),
];

const INSTALLSHIELD_SETUP_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "A file coded with its name is read, because the name is in the program. No setup with a password was found.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "Coded names and the settings of PackageForTheWeb are not read.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is compressed on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "All files are in the program. A cabinet set among them opens with its volumes.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The format has no comments.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "The setup records no dates or attributes, so there are none to restore.",
    ),
];

const INSTALL4J_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "A data file that is not a ZIP is listed and not read, because a password can protect it. No sample of one was found.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The names in a protected data file are not listed.",
    ),
    feature(
        F::SolidStreams,
        S::Partial,
        &[],
        "Files in an LZMA data file are reached through the ones before them.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "All files are in the installer.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The format has no comments.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Times can be restored. They have no time zone and are taken for the local time of this computer. The Unix modes that the ZIP can have are not restored.",
    ),
];

const WISE_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "No encrypted file was found. One is listed and not read.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "No encryption is known in this format.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is compressed on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "All files are in the installer. Installers for several floppy disks are not read.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The format has no comments.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Times can be restored. They have no time zone and are taken for the local time of this computer.",
    ),
];

/// The operations of a format that `engines` reads. A macro for the same
/// reason as `stream!`.
macro_rules! engine_operations {
    ($detect:literal, $list:literal, $metadata:literal, $read:literal, $test:literal $(,)?) => {
        &[
            offered(O::Detect, S::Partial, ENGINE_PROVIDER, $detect),
            offered(O::List, S::Partial, ENGINE_PROVIDER, $list),
            offered(O::Metadata, S::Partial, ENGINE_PROVIDER, $metadata),
            offered(O::ReadStream, S::Partial, ENGINE_PROVIDER, $read),
            offered(
                O::RawExtract,
                S::Partial,
                ENGINE_PROVIDER,
                "Copy the files as they are stored through the shared placement and collision policy.",
            ),
            not_offered(
                O::TransformedExport,
                S::Unsupported,
                &[],
                "Textures, sounds and models keep the form that the engine uses.",
            ),
            offered(O::Test, S::Partial, ENGINE_PROVIDER, $test),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ]
    };
}

const WITHOUT_COMMENTS: FeatureRecord = feature(
    F::Comments,
    S::Unsupported,
    &[],
    "The format has no comments.",
);
const WITHOUT_FILE_METADATA: FeatureRecord = feature(
    F::MetadataPreservation,
    S::Partial,
    &[],
    "Extraction keeps the paths and the data, which is all that the format has.",
);

const ASAR_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "The format has no encryption.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The format has no encryption.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is stored on its own. Files with the same contents can share their data.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "The format has no volumes. Files that are not in the archive are read from the folder with its name and .unpacked beside it.",
    ),
    WITHOUT_COMMENTS,
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Paths, links and which files are programs, which is all that the format has.",
    ),
];

const GODOT_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "An encrypted file is listed and not read. Its key is in the game and not in the PCK, and ArcForge does not look for it.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "A PCK with an encrypted list of files is refused by name.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is stored on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "A sparse PCK lists files that are beside it. They are named and not read. No sample of one was found.",
    ),
    WITHOUT_COMMENTS,
    WITHOUT_FILE_METADATA,
];

const RENPY_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "The format has no encryption. The key in the header of version 3.0 only hides the index.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The key in the header of version 3.0 is used. It is no password.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is stored on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "The format has no volumes. An archive of version 1.0 has its index in an .rpi file and its data in an .rpa file beside it. Open the .rpi file.",
    ),
    WITHOUT_COMMENTS,
    WITHOUT_FILE_METADATA,
];

const RPG_MAKER_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "The format has no password. Its files are masked with a key that is in the file, and they are read.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "Names and sizes are masked with a constant or a key in the header, and they are read.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is stored on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "The format has no volumes.",
    ),
    WITHOUT_COMMENTS,
    WITHOUT_FILE_METADATA,
];

const MPQ_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "The format has no password. The key of an encrypted file is made from its name, and the file is read if the archive has the name.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The tables are encrypted with a constant of the format, and they are read.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is compressed on its own.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "The format has no volumes.",
    ),
    WITHOUT_COMMENTS,
    WITHOUT_FILE_METADATA,
];

const UNITY_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "A bundle with the encryption of Unity China is refused by name. The key is not in the bundle.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The list of the files is not encrypted.",
    ),
    feature(
        F::SolidStreams,
        S::Partial,
        &[],
        "The files share blocks. For one file ArcForge unpacks the LZ4 blocks that have it, or an LZMA block from its start. Extract All unpacks an LZMA block once.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "The format has no volumes.",
    ),
    WITHOUT_COMMENTS,
    WITHOUT_FILE_METADATA,
];

const CREATEINSTALL_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "A file with a password is listed and not read. No sample of one was found.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "The list of files is not encrypted.",
    ),
    feature(
        F::SolidStreams,
        S::Partial,
        &[],
        "Files that share a solid block are reached through the ones before them.",
    ),
    feature(
        F::Volumes,
        S::Unsupported,
        &[],
        "An archive in several volumes is refused by name. No sample of one was found.",
    ),
    feature(
        F::Comments,
        S::Unsupported,
        &[],
        "The format has no comments.",
    ),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Times can be restored. Attributes are shown.",
    ),
];

const OBJECT_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "Opaque bytes only.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "No header password.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Independent file ranges.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A single file."),
    feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extraction keeps the paths and the data. Modification times can be restored, and those without a time zone are taken for the local time of this computer. ext, SquashFS and CramFS volumes, ISO images with Rock Ridge and UDF also give their permissions, as TAR does.",
    ),
];

const PDF_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Partial,
        &[],
        "The standard encryption with a password: RC4 with 40 to 128 bits, AES-128 and AES-256. Both passwords open a document. When only the attachments are encrypted, the list opens and a file asks for the password.",
    ),
    feature(
        F::HeaderEncryption,
        S::Partial,
        &[],
        "The names are encrypted too, so the list needs the password. A document that only limits what a reader may do needs none.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Each file is packed alone.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A single file."),
    feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extracted files get names and data. The dates of attachments can be restored.",
    ),
];

/// What extraction keeps from an Apple volume: on macOS the AppleDouble
/// member becomes the item's own metadata.
const APPLE_VOLUME_FEATURES: &[FeatureRecord] = &[
    feature(
        F::ContentEncryption,
        S::Unsupported,
        &[],
        "Opaque bytes only.",
    ),
    feature(
        F::HeaderEncryption,
        S::Unsupported,
        &[],
        "No header password.",
    ),
    feature(
        F::SolidStreams,
        S::Unsupported,
        &[],
        "Independent file ranges.",
    ),
    feature(F::Volumes, S::Unsupported, &[], "A single file."),
    feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
    feature(
        F::MetadataPreservation,
        S::Partial,
        &[],
        "Extraction keeps the paths and the data. On macOS a `._name` AppleDouble member becomes the item's resource fork, Finder info and extended attributes; elsewhere it is written as a file. Modification times can be restored, and so can the permissions of HFS+ and APFS, as for TAR.",
    ),
];

const fn setup_features(volumes: FeatureRecord, metadata: &'static str) -> [FeatureRecord; 6] {
    [
        feature(
            F::ContentEncryption,
            S::Unsupported,
            &[],
            "Encrypted files are not offered.",
        ),
        feature(
            F::HeaderEncryption,
            S::Unsupported,
            &[],
            "No encrypted headers.",
        ),
        feature(
            F::SolidStreams,
            S::Partial,
            &[],
            "Frames can share one compressed stream. A later file requires decoding its prefix.",
        ),
        volumes,
        feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
        feature(F::MetadataPreservation, S::Partial, &[], metadata),
    ]
}

pub const RECORDS: &[FormatRecord] = &[
    FormatRecord {
        id: "zip",
        label: "ZIP",
        level: Level::Free,
        matrix_row: MATRIX_ROWS[0],
        further_matrix_rows: &[MATRIX_ROWS[1], MATRIX_ROWS[2]],
        // Packages that are ZIP files. They open by their content with this
        // provider; no extension of theirs is claimed. See `PACKAGES` and
        // `SHARED_EXTENSIONS`.
        aliases: &[
            "z01", "jar", "war", "ear", "epub", "apk", "aab", "xapk", "apks", "apkm", "ipa",
            "docx", "xlsx", "pptx", "cbz",
        ],
        extensions: &["zip"],
        provider: Some("zip-rs"),
        operations: &[
            verified(O::Detect, "zip-rs"),
            verified(O::List, "zip-rs"),
            verified(O::Metadata, "zip-rs"),
            verified(O::ReadStream, "zip-rs"),
            verified(O::RawExtract, "zip-rs"),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            verified(O::Test, "zip-rs"),
            verified(O::Create, "zip-rs"),
            offered(O::Rewrite, S::Partial, "zip-rs", SAVE_LIMITS),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: ZIP_FEATURES,
        codecs: ZIP_CODECS,
        pending: &[],
        boundary: "A JAR, WAR, EAR, EPUB, APK, Office Open XML or CBZ file is read and saved as the ZIP it is. ArcForge does not check that the package is valid or its signature genuine; it refuses a change that would break a signature and keeps the `mimetype` entry of an EPUB or OpenDocument file first and stored. A script, a Chrome extension header or a JMOD header in front of a ZIP, and zeros or other bytes behind it, are counted in Info, and such a file is read only.",
    },
    FormatRecord {
        id: "zip64",
        label: "ZIP64",
        level: Level::Free,
        matrix_row: MATRIX_ROWS[0],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some("zip-rs"),
        operations: &[
            verified(O::Detect, "zip-rs"),
            verified(O::List, "zip-rs"),
            verified(O::Metadata, "zip-rs"),
            verified(O::ReadStream, "zip-rs"),
            verified(O::RawExtract, "zip-rs"),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            verified(O::Test, "zip-rs"),
            offered(
                O::Create,
                S::Partial,
                "zip-rs",
                "ZIP64 records are written when sizes, offsets or counts need them. Writes past 4 GiB are verified on some targets only; see docs/zip64-verification.md. Symbolic links are stored as links, as Info-ZIP's zip -y stores them, and never followed (docs/zip-browser.md#links-in-created-archives).",
            ),
            offered(
                O::Rewrite,
                S::Partial,
                "zip-rs",
                "Turned off for an archive with a ZIP64 extensible data sector, with the same entry limits as ZIP. Writes past 4 GiB are verified on some targets only; see docs/zip64-verification.md.",
            ),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: ZIP_FEATURES,
        codecs: ZIP_CODECS,
        pending: &[],
        boundary: "The variant an opened ZIP gets when any record or the footer uses ZIP64 fields.",
    },
    FormatRecord {
        id: "zip-recovered",
        label: "ZIP (recovered entries)",
        level: Level::Free,
        matrix_row: MATRIX_ROWS[0],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some("zip-scan"),
        operations: &[
            not_offered(
                O::Detect,
                S::Unsupported,
                &[],
                "Not detected: the user starts Scan for Entries after opening fails.",
            ),
            offered(
                O::List,
                S::Partial,
                "zip-scan",
                "Entries come from local headers up to the first damaged byte; the listing says where the scan stopped.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                "zip-scan",
                "Local-header metadata only; links, permissions and comments live in the missing directory.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                "zip-scan",
                "Stored and Deflate entries, checked against the local header's size and CRC.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                "zip-scan",
                "Stored and Deflate entries, checked against the local header's size and CRC.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                "zip-scan",
                "Every recovered entry is read and checked; damaged entries are reported one by one.",
            ),
            not_offered(
                O::Create,
                S::Unsupported,
                &[],
                "A recovered listing describes an existing file.",
            ),
            not_offered(
                O::Rewrite,
                S::Unsupported,
                &[],
                "Saving a recovered listing would publish unconfirmed metadata.",
            ),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "Encrypted entries are listed and refused.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The directory, where header encryption lives, is missing.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "ZIP compresses every entry on its own.",
            ),
            feature(F::Volumes, S::Unsupported, &[], "A scan reads one file."),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "Comments live in the missing directory.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Extraction follows the recovered-entry metadata policy in docs/zip-browser.md.",
            ),
        ],
        codecs: RECOVERED_CODECS,
        pending: &[],
        boundary: "A read-only listing of a damaged ZIP; it never replaces the source.",
    },
    FormatRecord {
        id: "7z",
        label: "7z",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[3],
        // A self-extracting 7z for Windows is a 7z after ArcForge's own
        // program (#120); 7z volumes are numbered byte splits.
        further_matrix_rows: &[MATRIX_ROWS[4]],
        // CB7 comics are 7z files.
        aliases: &["cb7", "7z sfx"],
        extensions: &["7z"],
        provider: Some(SEVENZ_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                SEVENZ_PROVIDER,
                "Recognizes the signature of a standalone archive, also in an entry of another archive, which opens through a private copy; `--open-as 7z` names it. A 7z after a Windows, Linux or macOS program, as in a self-extracting archive, is found within 64 KiB of the end of the program when its start header and next header match their CRCs; the program stays the file's default view and the archive is a choice of Open As (`--open-as 7z@OFFSET`). The 7z signature alone never counts.",
            ),
            offered(
                O::List,
                S::Partial,
                SEVENZ_PROVIDER,
                "Plain, compressed and AES-256 encrypted headers. An encrypted header needs the password, and one that does not decrypt it is reported as wrong. An archive you open can have any number of entries; only the decoder is limited, to the memory available. Opening shows its progress and stops on Cancel. A preview in the background reads headers up to 2 MiB.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                SEVENZ_PROVIDER,
                "Names, types, sizes, modification times, member CRCs, methods, filters and encryption. Solid blocks share packed bytes. Info shows where the archive of a self-extracting 7z starts.",
            ),
            with_evidence(
                offered(
                    O::ReadStream,
                    S::Partial,
                    SEVENZ_PROVIDER,
                    "Copy, LZMA, LZMA2, BZip2, Deflate, Deflate64, PPMd, Zstandard and Brotli, one or more of them in a row, with BCJ2, BCJ (x86, ARM, ARM Thumb, ARM64, PowerPC, SPARC, IA-64, RISC-V), Delta, Swap2 and Swap4 filters, AES-256 encrypted or not. LZ4, LZ5, Lizard and other methods are listed and named when a read needs them. Preview checks the member CRC and bounds the output, solid prefix, and filter lookahead; an automatic preview whose prefix, lookahead, packed bytes or header are over its budget waits for Load Preview.",
                ),
                &SEVENZ_EVIDENCE,
            ),
            offered(
                O::RawExtract,
                S::Partial,
                SEVENZ_PROVIDER,
                "Extract files, folders and symbolic links through the shared placement, link and collision policy. Devices, pipes and reparse points of Windows are left out and reported. Solid reads decode through the selected entries without writing the prefix. A file the password does not decrypt fails its CRC and is reported as Wrong password.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                SEVENZ_PROVIDER,
                "Checks entry sizes, recorded CRCs, and completed compression blocks.",
            ),
            with_evidence(
                offered(
                    O::Create,
                    S::Partial,
                    SEVENZ_PROVIDER,
                    "Creates 7z archives with Store or LZMA2, one block for each file or solid blocks of up to 256 MiB, encrypted with AES-256 and with encrypted names when asked, and verifies each output before publication, with progress and Stop and no entry, size or time limit unless the caller sets one; the stage keeps the free-space reserve of its volume. On Windows it also creates self-extracting archives: ArcForge's own console program, then the 7z, in a .exe, without a password, checked as the program will read it before it is published (#120).",
                ),
                &SEVENZ_EVIDENCE,
            ),
            with_evidence(
                offered(
                    O::Rewrite,
                    S::Partial,
                    SEVENZ_PROVIDER,
                    "Delete, rename, new folders, and files added or replaced from disk, saved as a new file or in place; a 7z after a program opens read-only, as a save would leave the program out. An ordinary save copies unchanged blocks with file CRCs, including encrypted blocks and methods ArcForge does not decode. A block that loses or replaces a file is decoded, checked and coded again, Copy as Copy and every other method as LZMA2, keeping its filter and encryption. New files are encrypted with the archive's password when anything in it is, and the header stays encrypted when it was. Splitting a block ArcForge does not decode, and an archive with header records it does not keep, are refused before anything is written. Set Password rewrites content with a new AES-256 key or removes encryption. A password change refuses blocks that need recoding if ArcForge cannot decode them or cannot check the retained data against file or block CRCs.",
                ),
                &SEVENZ_EVIDENCE,
            ),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            FeatureRecord {
                evidence: Some(&SEVENZ_EVIDENCE),
                ..feature(
                    F::ContentEncryption,
                    S::Partial,
                    &[],
                    "AES-256 with the archive's one password: read, written on create and kept by a save. 7z has no password check value, so a wrong password shows as a CRC mismatch, reported as Wrong password. Set Password rewrites content with a new AES-256 key or removes encryption. A password change refuses blocks that need recoding if ArcForge cannot decode them or cannot check the retained data against file or block CRCs.",
                )
            },
            FeatureRecord {
                evidence: Some(&SEVENZ_EVIDENCE),
                ..feature(
                    F::HeaderEncryption,
                    S::Partial,
                    &[],
                    "An encrypted header is read with the password, written on create when the names are to be encrypted, and changed explicitly with Set Password.",
                )
            },
            FeatureRecord {
                evidence: Some(&SEVENZ_EVIDENCE),
                ..feature(
                    F::SolidStreams,
                    S::Partial,
                    &[],
                    "Reads solid blocks, keeping decoder and filter state across members; creates solid blocks of up to 256 MiB; a save codes a block again when it loses or replaces a file, or when changing its encryption.",
                )
            },
            feature(
                F::Volumes,
                S::Unsupported,
                &[],
                "The format has no volume layout of its own: 7-Zip writes volumes as numbered byte splits of one archive (name.7z.001, name.7z.002, …), which the shared split reader opens from any part as the joined 7z, naming a missing or short part, and which `afc split` writes from a 7z (#84). Swapped or repeated parts are refused by the 7z they make, its signature or checksums. New Archive and `create --volume-size` write them (#1125).",
            ),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "7z has no archive comment. A header with entry comments, which some writers add as a file property, lists, and is not edited, as a save would lose them.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "The explicit metadata option restores recorded UTC modification times on verified outputs. A save keeps every entry's names, times, attributes and anti-item flag. AppleDouble files (._name) follow the macOS metadata choice of docs/apple-double.md.",
            ),
        ],
        codecs: &[
            sevenz_codec("stored", S::Partial, SEVENZ_WRITTEN),
            sevenz_codec("lzma", S::Unsupported, SEVENZ_READ_ONLY),
            sevenz_codec("lzma2", S::Partial, SEVENZ_WRITTEN),
            sevenz_codec("bzip2", S::Unsupported, SEVENZ_READ_ONLY),
            sevenz_codec("deflate", S::Unsupported, SEVENZ_READ_ONLY),
            sevenz_codec("deflate64", S::Unsupported, SEVENZ_READ_ONLY),
            sevenz_codec("ppmd", S::Unsupported, SEVENZ_READ_ONLY),
            sevenz_codec("zstd", S::Unsupported, SEVENZ_READ_ONLY),
            sevenz_codec("brotli", S::Unsupported, SEVENZ_READ_ONLY),
        ],
        pending: &[],
        boundary: "Built into the shared Rust engine. See [7z support](sevenz.md) for the method and filter matrix, reproduction and limits.",
    },
    tar!(
        TarVariant::Ustar,
        // CBT comics are TAR files.
        &["ustar", "v7 tar", "cbt"],
        &[
            "tar", "tgz", "tbz", "tbz2", "tb2", "txz", "tzst", "tlz4", "tlz", "taz"
        ],
        "A USTAR or Seventh Edition header with a valid checksum, raw or as the first 512 decoded bytes of a compressed stream.",
        TAR_CREATE_USTAR,
        TAR_REWRITE_USTAR,
    ),
    tar!(
        TarVariant::Pax,
        &["pax", "posix tar"],
        &[],
        "A USTAR header with a valid checksum and PAX extended records, raw or inside a compressed stream.",
        TAR_CREATE_PAX,
        TAR_REWRITE_PAX,
    ),
    tar!(
        TarVariant::Gnu,
        &["gnu tar", "gtar"],
        &[],
        "A GNU header, or GNU long-name records, base-256 numbers or sparse maps, raw or inside a compressed stream.",
        TAR_CREATE_GNU,
        TAR_REWRITE_GNU,
    ),
    stream!(
        StreamFormat::Gzip,
        &["gz"],
        "Signature 1F 8B with method 8.",
        "Header name, time and comment, shown in Info. The size is unknown until the stream is read: ISIZE holds the last member's size modulo 4 GiB.",
        "Decodes every member and checks its CRC-32 and ISIZE.",
        writes(
            "One file at levels 1 to 9, default 6. No name, time or operating system is stored, as with gzip -n, so the same file and level give the same bytes.",
        ),
        "A header comment is shown in Info and never written.",
    ),
    stream!(
        StreamFormat::Zlib,
        &["zz"],
        "Not from content, which has no signature: a .zz name and a valid zlib header, after every signature check fails.",
        "The check. Whether a preset dictionary is needed is reported when the stream is read. The size is unknown until then.",
        "Decodes the stream and checks its Adler-32. A stream that needs a preset dictionary is refused with the dictionary's Adler-32.",
        writes("One file at levels 1 to 9, default 6, without a preset dictionary."),
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Bzip2,
        &["bz2", "bz"],
        "Signature BZh and a block size digit.",
        "Block size. The size is unknown until the stream is read.",
        "Decodes every concatenated stream and checks its block and stream CRCs. libbzip2 reports a CRC mismatch and invalid data alike, so both are reported as damage.",
        writes("One file at block sizes 1 to 9, default 9."),
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Xz,
        &["xz"],
        "The XZ stream header magic.",
        "Check type, and the decompressed size from the index of every concatenated stream.",
        "Decodes every stream and checks its block checks, each index record against its block, and the footer. Stream padding in groups of four zero bytes is accepted. A file with any stream of check type None is reported unverified.",
        writes(
            "One file at presets 0 to 6, default 6, with a CRC64 check. Presets 7 to 9 need 186 to 674 MiB to encode and are not offered.",
        ),
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::LzmaAlone,
        &["lzma"],
        "Not from content, which has no signature: a .lzma name and a valid header, after every signature check fails.",
        "Properties, dictionary size, and the size when the header declares it.",
        "Decodes to the end marker or the declared size, and accepts an end marker after a declared size. The format has no check, so a successful test is reported unverified.",
        READ_ONLY_LZMA,
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Zstd,
        &["zst", "zstd"],
        "A Zstandard frame magic, or a skippable frame first.",
        "Window size and content checksum of the first frame. The size is unknown until the stream is read.",
        "Decodes every frame, skips skippable frames, and checks each content checksum and each recorded content size. Frames without a checksum are reported unverified. A file whose first frame names a dictionary asks for the dictionary file, which must have that ID (#380); a frame elsewhere that needs one is refused with its ID.",
        writes(
            "One file at level 1, 2 or 3 (#380), with a content checksum: ruzstd's fastest level, then zstd-codec's Better and Best.",
        ),
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Brotli,
        &["br"],
        "Not from content, which has no signature: a .br name and a first byte that is not the large-window code, after every signature check fails.",
        "Window size. The size is unknown until the stream is read.",
        "Decodes the stream. The format has no check, so a successful test is reported unverified.",
        writes("One file at qualities 0 to 11, default 9, with a 4 MiB window."),
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Lzip,
        &["lz"],
        "Signature LZIP. Version 1 is decoded; another version is refused as unsupported.",
        "Dictionary size, and the decompressed size from the trailer of every member.",
        "Decodes every member and checks its CRC-32, data size and member size.",
        writes("One file at presets 0 to 6, default 6, as one member."),
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Lz4,
        &["lz4"],
        "Signature 04 22 4D 18, or 02 21 4C 18 of the legacy frame that lz4 -l and Linux kernels have. Skippable frames can stand before it.",
        "Block size and checks of the first frame. The size is unknown until the stream is read, because a file can hold several frames.",
        "Decodes every frame and checks its header, block and content checksums and its content size. Without a content checksum in each frame the test is reported unverified. A legacy frame has no check and no end mark, so a file cut after a whole block of 8 MiB reads as a shorter one.",
        READ_ONLY_LZ4,
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Lzop,
        // The system is not told of `.lzo`: see `SHARED_EXTENSIONS`.
        &[],
        "Signature 89 4C 5A 4F 00 0D 0A 1A 0A.",
        "The name and the time in the first header, which are shown and never used, and the size and the check of its blocks. When lzop put several files into one, a warning gives their number. The size is unknown until the file is read.",
        "Decodes every file in it, one behind the other, and compares the checksum of each header and the Adler-32 or CRC-32 of each block, of the packed form as well. Blocks without a checksum (lzop -F) are reported unverified. The filters of lzop --filter are read.",
        READ_ONLY_LZOP,
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Compress,
        &["Z"],
        "Signature 1F 9D.",
        "Largest code width. The size is unknown until the stream is read.",
        "Decodes every code. The format has no size or check, so a successful test is reported unverified, and a cut-short file reads as a shorter one.",
        READ_ONLY_COMPRESS,
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Szdd,
        &[],
        "Signature SZDD 88 F0 27 33, whatever the name is: SETUP.EX_, README.TX_.",
        "The size, and the last letter of the name, which the header keeps.",
        "Decodes as many bytes as the header says. The format has no check, so a successful test is reported unverified.",
        READ_ONLY_SZDD,
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::DeflateRaw,
        &[],
        "Choose --open-as deflate-raw. No signature or suffix selects this format.",
        "A 32 KiB history window. The size is unknown until decoded.",
        "Requires a complete Deflate stream with no trailing bytes. No checksum is stored, so a successful read is unverified.",
        READ_ONLY_RAW,
        NO_COMMENTS,
    ),
    stream!(
        StreamFormat::Lzma2Raw,
        &[],
        "Choose --open-as lzma2-raw. No signature or suffix selects this format.",
        "Uses an 8 MiB dictionary. The size is unknown until decoded.",
        "Requires a complete LZMA2 stream with no trailing bytes. No checksum is stored, so a successful read is unverified.",
        READ_ONLY_RAW,
        NO_COMMENTS,
    ),
    FormatRecord {
        id: "rar",
        label: "RAR",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[7],
        further_matrix_rows: &[],
        // CBR comics are RAR files.
        aliases: &["rar5", "cbr"],
        extensions: &["rar"],
        provider: Some(RAR_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                RAR_PROVIDER,
                "The RAR 1.3, RAR 1.5 to 4 and RAR 5 signatures at the start of the file, and a self-extracting RAR: a Windows, Linux or macOS program with a RAR archive in its first 8 MiB, which opens like the archive alone. Up to 32 RAR 1.5 or RAR 5 signatures in the program are tried in order until one starts an archive whose headers check out; a RAR 1.3 one counts only after RAR 1.4's self-extractor marker. A program without such an archive keeps the program diagnosis.",
            ),
            offered(
                O::List,
                S::Partial,
                RAR_PROVIDER,
                "Every generation from RAR 1.3 to 7, solid or not. Legacy names without a Unicode field use the encoding detected across all names and wait for confirmation, as ZIP's do. A volume set opens from any of its volumes (#84). An archive whose headers are encrypted, RAR 5 or RAR 2.9 to 4, opens with the password given for the session; RAR 5 says when the password is wrong, while RAR 4 can only say that the decrypted headers fail their checksum, which damage would also cause.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                RAR_PROVIDER,
                "Info shows the version, where a self-extracting archive starts, solid and locked flags, recovery record, comment and each entry's method, dictionary, host, times, attributes, CRC32 or BLAKE2sp and link target.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                RAR_PROVIDER,
                "Preview and Hash decode one file; in a solid archive the files before it are decoded too, as RAR itself does.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                RAR_PROVIDER,
                "Files and folders, each checked against its CRC32 or BLAKE2sp before it is kept; a solid archive is decoded once for the whole selection. Symbolic links and junctions are created when their target stays inside the destination and refused otherwise; a hard link links to its file and a file copy copies it, or either is decoded from the archive when its file is not extracted. Encrypted files are decrypted with the session's password; without one, extraction asks for it before anything is written.",
            ),
            not_offered(
                O::TransformedExport,
                S::Unsupported,
                &[],
                "RAR stores each payload as a file; there is no decoded or converted representation to export.",
            ),
            offered(
                O::Test,
                S::Partial,
                RAR_PROVIDER,
                "Decodes every file and checks its CRC32 or BLAKE2sp, going on past a damaged one. An older link, whose target is its data, is checked the same way; a RAR 5 link is verified by its header, whose CRC32 is checked on opening, and a hard link or file copy by the file it names. Encrypted files are tested with the session's password; without one they are reported as needing it, and with a wrong one as such, separately from damage.",
            ),
            offered(
                O::Create,
                S::Partial,
                RAR_PROVIDER,
                "New Archive and `create --format rar` write RAR 5 or RAR 4, stored or at RAR's levels Fastest to Best, solid or not; RAR 5 also offers Smallest (`--level smallest`), rars's own level 5, a few percent smaller than Best at several times its time. Each file is read with the ZIP writer's checks, and the archive is decoded and compared with what was read before it is published. Choosing solid RAR 4 warns that libarchive cannot open it (#404). A password, typed twice, encrypts the files and optionally the headers, and the read-back decrypts with it. Several parts in New Archive, or `--volume-size`, writes a volume set instead (#84): RAR 5 names it name.part01.rar on, RAR 4 name.rar, name.r00 on; RAR 4 sets are not encrypted. The whole set is written into a private stage, opened from its first volume with the checks any set gets and decoded, and only then is each volume given its name with an exclusive hard link, or on FAT and exFAT an exclusive rename or a rename over an empty placeholder created under the name, never replacing a file; a volume that cannot be published removes the ones already published, and canceling leaves no volume. Recovery data in New Archive, or `--recovery-record PERCENT` and `--recovery-volumes COUNT|PERCENT%`, adds a recovery record of 1% to 100% (RAR's -rr; each volume of a set gets its own, a RAR 4 set none) and, beside a RAR 5 set, recovery volumes name.part01.rev on (RAR's -rv), written from the staged set and published with it (#83). Headers carry the flags RAR gives them, so RAR 7.23 repairs ArcForge's archives from their records byte for byte and rebuilds their volumes from ArcForge's recovery volumes.",
            ),
            OperationRecord {
                operation: O::Rewrite,
                status: S::Partial,
                provider: Some(RAR_PROVIDER),
                evidence: None,
                pending: &[],
                note: "Save and Save As delete and rename entries and folders and set or clear the comment, in RAR 1.5 to 4 and RAR 5. rars writes the whole archive again. The files a non-solid archive keeps keep their packed data, so a save reads and writes about the archive's size once and decodes nothing it keeps (#448); the files of a solid archive are decoded, checked and packed again at the highest level the source used. Times, attributes, host system, comments, links, solid mode, checksum type, the recovery record (RAR 5, RAR 2.9 to 4, or a RAR 2.0 protect header) and quick-open data are kept; the stage is read back and compared with the source before it is published, decoding the files packed again, comparing the headers, coding and packed bytes of the files copied, and checking that the quick-open data repeats each header as written. Before copying, a source with a recovery record is checked against it; when it finds damage, the kept files are decoded and a damaged one refuses the save until the archive is repaired. Without a recovery record the copied files are not checked, and the save says how many. A self-extracting archive keeps its program byte for byte in front of the archive. An encrypted archive is saved with the session's password and stays encrypted as it was: behind encrypted headers, RAR 5 or RAR 2.9 to 4, its headers, files, comment and quick-open data, and a new comment too (#402, #507); behind readable headers, each file that was encrypted, with its own cipher from RAR 1.5's to AES-256, and the comment if it was (#507). A save without the password asks for it; before writing anything it checks that the password opens every encrypted file it keeps, by RAR 5's check value or by decoding a RAR 1.5 to 4 file, refuses a wrong one, and names a file under another password. Turned off for a solid archive with encrypted files whose checksums are BLAKE2sp MACs alone, locked and RAR 1.3 archives, an unreadable archive comment, solid archives with files packed with RAR 7 compression, which a save packs again (a non-solid archive's are copied), files packed with a method ArcForge does not know, a recovery record rars cannot write again such as a RAR 1.5 one, and archives holding something else rars cannot write again. Adding files and new folders are not offered.",
            },
            offered(
                O::Repair,
                S::Partial,
                RAR_PROVIDER,
                "Archive > Repair Archive… and `repair` write a repaired copy of a RAR 2.0 to 7 archive or volume from its recovery record into a new file, as RAR's r does, and check it: repaired again, its record must find nothing left to repair. An archive whose headers are damaged so that it does not open is repaired from the RAR 5 record found in its bytes; Repair… in the open alert starts it. Damage the record does not cover, such as a RAR 2.0 to 4 main header, which RAR cannot repair either, is refused with the reason, as is an archive without a record. Archive > Rebuild Volumes… and `rebuild-volumes` rebuild the missing and damaged volumes of a RAR 3 to 7 set from its recovery volumes (.rev), byte for byte as RAR's rc does, and `check-volumes` says which volumes are missing or damaged (exit 10). Each rebuilt volume is checked against the recovery volumes before any appears. Neither operation changes a file it reads or replaces one, so a damaged volume is rebuilt into another folder; canceling or a failure leaves nothing. Repair and rebuilding read and write a stripe at a time, without a size or time limit; an archive that does not open and a RAR 5 archive that ends at its recovery record are read whole for the repair.",
            ),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Partial,
                &[],
                "Files encrypted with AES-256 (RAR 5), AES-128 (RAR 2.9 to 4) or the older RAR ciphers are previewed, tested and extracted with the password given once for the session; it is reused for every file of the archive and never guessed. RAR 5's check value refuses a wrong password before any data is decrypted; older versions show it only as a checksum failure. Info shows content encryption apart from header encryption. New RAR 4 and RAR 5 archives are encrypted with a password typed twice or suggested. The desktop remembers a password in the system's credential store when the user chooses to, tries a remembered one once, and forgets one the archive refuses (#49). Save writes them again with that password, each file with its own cipher (#507).",
            ),
            feature(
                F::HeaderEncryption,
                S::Partial,
                &[],
                "An archive whose headers are encrypted, RAR 5 or RAR 2.9 to 4, asks for its password when it is opened, or uses a remembered one, and opens with it; New Archive's Encrypt Files and Names writes one. Save keeps them encrypted, RAR 5 (#402) and RAR 2.9 to 4 (#507).",
            ),
            feature(
                F::SolidStreams,
                S::Partial,
                &[],
                "Solid archives of every generation are decoded once in archive order for an extraction or test; a file read alone decodes the files before it.",
            ),
            feature(
                F::Volumes,
                S::Partial,
                &[],
                "A volume set, name.part1.rar, name.part2.rar, … or name.rar, name.r00, name.r01, … with a self-extracting first volume or not, opens from any of its volumes. The other volumes are found by name in the opened file's folder; a missing one is named, and nothing else is searched. Each volume is checked before anything is decoded: its recorded number must follow the one before, its kind of set must match, a member it continues must be the one the volume before ended with, and it must not be cut short; the volume that fails is named. A volume that is elsewhere or named otherwise can be chosen: Choose File… in the alert opens the platform's open panel, and the CLI takes `--sidecar NAME=PATH`; a missing part exits 17 and a refused one, such as a link, exits 18. Files split across volumes, encrypted and solid sets preview, test and extract; Info lists the volumes and says which hold each file. A volume set is read only: editing and Save As are turned off. A volume inside another archive is refused with that reason: a set opens only from its own files in a folder. A recovery volume (.rev) is refused as one when opened, RAR 5 by its signature and RAR 3 by its trailer or old-style name with a volume of its set beside it (alone, a RAR 3 one is not an archive, as other .rev files are not), and a missing volume is named; with recovery volumes of its set beside it, Rebuild Volumes… in the alert, or `rebuild-volumes`, rebuilds it from them. Each of these refusals exits 7 in the CLI. New Archive and `create --volume-size` write volume sets.",
            ),
            feature(
                F::Comments,
                S::Partial,
                &[],
                "Info shows the archive comment, and Save sets or clears it: UTF-8 in RAR 5, ASCII in RAR 1.5 to 4, whose comments record no encoding.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "The ZIP extraction policies in docs/zip-browser.md, applied to RAR's modification times and Unix permissions. AppleDouble files (._name) follow the macOS metadata choice of docs/apple-double.md.",
            ),
        ],
        codecs: RAR_CODECS,
        pending: &[],
        boundary: "Reading, testing and extracting RAR 1.3 to 7, creating RAR 4 and RAR 5 with recovery records and recovery volumes, deleting, renaming and commenting in RAR 1.5 to 5, repairing from a recovery record and rebuilding volumes from recovery volumes (#83). Reading and writing encrypted archives with a session password or one remembered in the system's credential store (#49), and reading and writing volume sets (#84), and editing encrypted archives with it (#402, #507).",
    },
    package!(
        PackageFormat::Ar,
        CONTAINER_PROVIDER,
        &[],
        &["a"],
        detect: "By the signatures !<arch>, !<thin> and <bigaf>. An archive whose first member is debian-binary opens as a DEB, with AR under Open As. A thin archive lists its members before any files are chosen.",
        metadata: "Names from the header, the GNU name table and BSD's names before the data, with which of them; modification time, owner and group IDs and permissions. The symbol table is named in Info and not listed.",
        test: "Reads every member and checks the headers. AR records no check of the data, so every member is reported unverified.",
        create: ARCHIVE_CREATE,
        rewrite: ARCHIVE_REWRITE,
        streams: "Independent stored members, in link order for AIX big archives.",
        comments: "AR has no comments.",
        codecs: &[package_codec("stored", "Members are stored as they are.")],
        boundary: "Common, GNU, BSD and AIX big archives with duplicate names. GNU thin members require individually chosen sibling files of the recorded size. Directory paths, links and references to other archives are unsupported. AIX big archives with free lists need compaction first. Support for the older AIX small format (<aiaff>) is not planned because its link layout differs and there is no independently verified small-format fixture. Object files are read as files, without interpreting symbols.",
    ),
    package!(
        PackageFormat::Cpio,
        CONTAINER_PROVIDER,
        &[],
        &["cpio", "cpgz"],
        detect: "By a valid header: new ASCII, with and without sums, portable ASCII, and old binary in both byte orders. A compressed stream whose decoded start is one opens as the CPIO, with the stream under Open As; .cpgz is CPIO in gzip.",
        metadata: "Names, modification times, owner and group IDs, permissions, device numbers and hard links, and which header each member has.",
        test: "Reads every member and checks headers and sizes. The crc format records the sum of each file's bytes, which is compared, and a compressed CPIO is verified by its stream's own check. Other members are reported unverified.",
        create: ARCHIVE_CREATE,
        rewrite: ARCHIVE_REWRITE,
        streams: "A compressed CPIO is one stream: members asked for in archive order are read in one pass, and a member before the current one decodes the stream again from its start.",
        comments: "CPIO has no comments.",
        codecs: &[
            package_codec("stored", "No compression around the CPIO."),
            package_codec("deflate", "gzip or zlib around the CPIO."),
            package_codec("bzip2", "bzip2 around the CPIO."),
            package_codec("lzma2", "XZ around the CPIO."),
            package_codec("lzma", "lzip or .lzma around the CPIO."),
            package_codec("zstd", "Zstandard around the CPIO."),
            package_codec("brotli", "Brotli around the CPIO, with a .br name."),
            package_codec("lz4", "LZ4 around the CPIO, as in the images that start Linux."),
            package_codec("lzo", "lzop around the CPIO, as in the images that start Linux."),
            package_codec("lzw", "Unix compress around the CPIO."),
            package_codec("lzss", "SZDD around the CPIO."),
        ],
        boundary: "All archives of a file that has several, one after the other, as an image that starts Linux does, also when only some of them are compressed. The last file with a path is extracted, and data after the archives that is no CPIO gives a warning. See [Packages](packages.md#images-that-start-linux).",
    ),
    package!(
        PackageFormat::Aar,
        CONTAINER_PROVIDER,
        &[],
        &["aar", "yaa"],
        detect: "AA01 and YAA1 headers, or an Apple compression frame followed by Apple Archive headers. A filename alone is insufficient.",
        metadata: "UTF-8 paths, type, link target, mode, owner and group IDs, data length and modification time. Auxiliary blobs are skipped by length.",
        test: "Reads files and compares all recorded POSIX cksum, SHA-1, SHA-256, SHA-384 and SHA-512 values. Files without a digest or a verified covering stream remain unverified.",
        create: ARCHIVE_CREATE,
        rewrite: ARCHIVE_REWRITE,
        streams: "A compressed archive is read in order. Going back starts a new decoder.",
        comments: "No editable archive comment.",
        codecs: &[
            package_codec("stored", "Plain headers and raw chunks."),
            package_codec("deflate", "Zlib in pbzz."),
            package_codec("lzma2", "XZ in pbzx, as aa -a lzma writes."),
            package_codec("lzfse", "LZFSE v2, LZVN and literal blocks in pbze or pbzx."),
            package_codec("lz4", "Apple LZ4 frames in pbz4."),
        ],
        boundary: "Read-only. LZFSE and LZ4 compressed chunks can expand to 64 MiB each. Encrypted archives, patches, data-free manifests and LZFSE v1 blocks are unsupported. Devices are never created. Links follow the extraction policy.",
    ),
    package!(
        PackageFormat::Xar,
        CONTAINER_PROVIDER,
        &[],
        &["xar"],
        detect: "By the signature xar!. An archive with PackageInfo or Distribution at its top, or PackageInfo in a top folder, opens as a PKG, with XAR under Open As.",
        metadata: "Names, modification times, owners and groups, permissions, device numbers, links and the encoding of each member from the table of contents; extended attributes are named.",
        test: "The table of contents must match its checksum before anything is listed. Each member is compared with the SHA-1, SHA-256, SHA-512 or MD5 the table records for it.",
        create: ARCHIVE_CREATE,
        rewrite: ARCHIVE_REWRITE,
        streams: "Each member is compressed on its own.",
        comments: "XAR has no comments.",
        codecs: &[
            package_codec("stored", "Members stored as they are."),
            package_codec("deflate", "The gzip encoding, which holds zlib data."),
            package_codec("bzip2", "The bzip2 encoding."),
            package_codec("lzma", "The lzma encoding; XZ data under that name is read too."),
            package_codec("lzma2", "The xz encoding."),
        ],
        boundary: "Format version 1. An encoding of another name is listed and its member refused by name.",
    ),
    package!(
        PackageFormat::Deb,
        PACKAGE_PROVIDER,
        &["udeb"],
        &["deb"],
        detect: "By the ar signature with debian-binary as the first member, or by the version line of the format before 2.0. Open As AR shows the members as they are.",
        metadata: "The fields of the control file as data: name, version, architecture, description, maintainer, dependencies and others, and the names of the scripts. A signature member is reported as present or absent and is never checked, so neither opening nor testing says who made the package.",
        test: "Reads both members to their end and compares the check of their compression. Installed files are also compared with the package's md5sums list, which is all that a stored or .lzma member has.",
        create: PACKAGE_CREATE,
        rewrite: PACKAGE_REWRITE,
        streams: "The control and the data member are one stream each, decoded in archive order.",
        comments: "DEB has no comments; the description is shown in Info.",
        codecs: &[
            package_codec("stored", "control.tar and data.tar."),
            package_codec("deflate", "gzip members."),
            package_codec("bzip2", "A bzip2 data member."),
            package_codec("lzma", "An .lzma data member."),
            package_codec("lzma2", "XZ members."),
            package_codec("zstd", "Zstandard members, as Ubuntu writes."),
        ],
        boundary: "The installed files are at the top and the package's own files in Package Data. Nothing installs, and no script runs. Dependencies are text.",
    ),
    package!(
        PackageFormat::Rpm,
        PACKAGE_PROVIDER,
        &["srpm"],
        &["rpm"],
        detect: "By the signature of the RPM lead. Versions 3, 4 and 6 of the format, binary and source packages.",
        metadata: "The header as data: name, version, architecture, summary, license, build host and time, digests and scripts, and each file's owner, permissions and flags; a file that the package only names is counted and not listed. A signature is reported as present or absent and is never checked, so neither opening nor testing says who made the package.",
        test: "When a package opens, every recorded SHA-1, SHA-256 or SHA3-256 header digest must match. ArcForge checks the stored and decoded payload against the recorded SHA-256, SHA-512 and SHA3-256 digests, and separately checks any MD5 of the header and payload. The report names any unsupported payload digest algorithm. A mismatch in any check is damage. Each file is compared with the digest in the header. Signatures are not verified.",
        create: PACKAGE_CREATE,
        rewrite: PACKAGE_REWRITE,
        streams: "The payload is one stream: files asked for in archive order are read in one pass.",
        comments: "RPM has no comments; the description is shown in Info.",
        codecs: &[
            package_codec("stored", "A payload without compression."),
            package_codec("deflate", "A gzip payload."),
            package_codec("bzip2", "A bzip2 payload."),
            package_codec("lzma", "An lzma payload."),
            package_codec("lzma2", "An XZ payload."),
            package_codec("zstd", "A Zstandard payload."),
        ],
        boundary: "Payloads in CPIO, with names in it or in the header alone. A delta RPM or an unknown compressor still lists files from the header and explains why their content is unavailable. Reconstructing deltas is not planned because it requires the exact installed base package, which ArcForge does not consult. Nothing installs, and no script runs.",
    ),
    package!(
        PackageFormat::Pkg,
        PACKAGE_PROVIDER,
        &["mpkg"],
        &["pkg"],
        detect: "By the XAR signature and PackageInfo or Distribution in its table of contents. Open As XAR shows the members as they are.",
        metadata: "Identifier, version, title, install location, installed size and the components of a product, from PackageInfo and Distribution, and the names of the scripts. A signature is reported as present or absent and is never checked, so neither opening nor testing says who made the package.",
        test: "Every member is compared with its checksum in the table of contents, the payloads when the package opens and again to their end in a test.",
        create: PACKAGE_CREATE,
        rewrite: PACKAGE_REWRITE,
        streams: "A component's payload is one stream, decoded in archive order.",
        comments: "PKG has no comments.",
        codecs: &[
            package_codec("stored", "Members stored as they are."),
            package_codec("deflate", "A gzip payload, and the XAR's gzip encoding."),
            package_codec("bzip2", "The XAR's bzip2 encoding."),
            package_codec("lzma", "The XAR's lzma encoding."),
            package_codec("lzma2", "A payload in pbzx chunks, as pkgbuild --compression latest writes."),
            package_codec("lzfse", "LZFSE v2 or LZVN in an Apple Archive payload."),
            package_codec("lz4", "Apple LZ4 in an Apple Archive payload."),
        ],
        boundary: "Flat component and product packages. The files are shown where they would be installed and the package's own files in Package Data. CPIO and Apple Archive payloads expand into their files. The older package that is a folder is not a file to open. Nothing installs, and no script runs.",
    ),
    FormatRecord {
        id: "cab",
        label: "Microsoft Cabinet",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[9],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["cab"],
        provider: Some(CAB_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                CAB_PROVIDER,
                "The MSCF signature followed by four zero bytes, also behind a Windows, DOS or Linux program and in the CABINET resource of an IExpress setup (#1119). An InstallShield cabinet, which starts with ISc(, is [another format](installshield.md).",
            ),
            offered(
                O::List,
                S::Partial,
                CAB_PROVIDER,
                "Every file of a cabinet or of its set, with no entry, metadata, read or time limit: opening shows its progress and stops when canceled. Counts, offsets and sizes are checked against the cabinet's length before they are used; the files of a cabinet damaged after its records are listed, and those past the damage fail when read.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                CAB_PROVIDER,
                "Names, UTF-8 where a file's attributes say so, sizes, MS-DOS times, attributes, each file's folder and method, the cabinets of a set and their reserved space. An Authenticode signature is reported as present and never checked, so neither opening nor testing says who signed the cabinet.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                CAB_PROVIDER,
                "Stored, MSZIP, LZX and Quantum folders, LZX with windows of 32 KiB to 2 MiB and Quantum with windows of 1 KiB to 2 MiB. A file in a stored folder reads its own blocks; one in a compressed folder is decoded from the folder's start, within the preview's read, memory and time limits. Each block checksum the cabinet records is compared as the block is read.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                CAB_PROVIDER,
                "Files through the shared placement and collision policy: a path outside the destination is refused, and two files of one name stay two entries, and an extraction to one folder gives the second a new name. Each folder is decoded once, in archive order. Attributes are shown and not applied.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                CAB_PROVIDER,
                "Decodes every file and compares the checksum of every data block that records one; a file in blocks without a checksum is reported unverified. A cabinet records no checksum of decoded data.",
            ),
            offered(
                O::Create,
                S::Partial,
                CAB_PROVIDER,
                "Writes one cabinet with stored files. The staged file is checked against the selected inputs before publishing. Parent paths imply folders, and empty folders are refused.",
            ),
            not_offered(
                O::Rewrite,
                S::Unsupported,
                &[],
                "Rewriting is unavailable: a changed cabinet would lose its Authenticode signature, and an installer would no longer find it in its set.",
            ),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "The format has no encryption.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The format has no encryption.",
            ),
            feature(
                F::SolidStreams,
                S::Partial,
                &[],
                "A compressed folder is one stream for its files: a test or an extraction decodes it once from its start, a preview up to the file.",
            ),
            feature(
                F::Volumes,
                S::Partial,
                &[],
                "A cabinet set opens from any of its cabinets: the others are found through the names each cabinet records, in the same folder, or chosen with Choose File… or `--sidecar`, and a missing cabinet or one of another set, place or method is named. A file that continues across cabinets reads as one.",
            ),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Times can be restored. They have no time zone and are taken for the local time of this computer. Attributes are shown and not applied.",
            ),
        ],
        codecs: &[
            cab_codec(
                "stored",
                S::Partial,
                S::Partial,
                &[],
                "Blocks stored as they are.",
            ),
            cab_codec(
                "mszip",
                S::Partial,
                S::Unsupported,
                &[],
                "Deflate blocks of at most 32 KiB, each with the 32 KiB of data before it as its history.",
            ),
            cab_codec(
                "lzx",
                S::Partial,
                S::Unsupported,
                &[],
                "Windows of 2^15 to 2^21 bytes, decoded by the lzxd crate; damaged data is reported, never a crash.",
            ),
            cab_codec(
                "quantum",
                S::Partial,
                S::Unsupported,
                &[],
                "Windows of 2^10 to 2^21 bytes, decoded by ArcForge's own decoder, written from a public description of the format; damaged data is reported, never a crash. ArcForge does not write Quantum.",
            ),
        ],
        pending: &[],
        boundary: "Microsoft cabinets and cabinet sets; see [CAB support](cab.md). [InstallShield cabinets](installshield.md) are another format, and the cabinets inside an MSI package are read through the MSI record (#90).",
    },
    FormatRecord {
        id: "wim",
        label: "Windows image",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[10],
        further_matrix_rows: &[MATRIX_ROWS[12]],
        aliases: &[],
        extensions: &["wim", "swm", "esd"],
        provider: Some(WIM_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                WIM_PROVIDER,
                "The MSWIM signature, of an image file, a part of a split one or an ESD file. A pipable image, a layout of wimlib, is named and refused.",
            ),
            offered(
                O::List,
                S::Partial,
                WIM_PROVIDER,
                "The files of one image at the top, or a folder for each of several images, named by number and name. No entry, metadata, read or time limit in work the user starts: opening shows its progress and stops when canceled. Every size, offset and count is checked against the file before it is used, and a list of files that leads back to itself is refused. An image whose metadata is damaged is named, and the others are listed.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                WIM_PROVIDER,
                "For the file: the images with their names and editions, compression, parts, identifier and integrity table. For an entry: times, attributes, short name, owner, group and number of access rules, alternate data streams, hard links, reparse point, SHA-1 and how its data is stored.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                WIM_PROVIDER,
                "Stored, XPRESS, LZX and LZMS data, alone or in solid resources, decoded a chunk at a time and compared with its SHA-1. A file in solid data needs the chunk around it, 64 MiB in an ESD file, within the preview's read, memory and time limits.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                WIM_PROVIDER,
                "Files through the shared placement and collision policy, in the order of solid data. No privilege or mounting is needed, and none is used: security descriptors, attributes, short names and alternate data streams are shown and not applied.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                WIM_PROVIDER,
                "Decodes the data of every file and alternate data stream and compares its SHA-1. The metadata of every image is compared when the file opens. The integrity table, which covers the file as stored, is not compared.",
            ),
            offered(
                O::Create,
                S::Partial,
                WIM_PROVIDER,
                "Writes a WIM with one image: LZX, XPRESS or stored data in chunks of 32 KiB, equal files stored once, and an integrity table. The new file is read back and compared with the selected inputs before it is published.",
            ),
            offered(
                O::Rewrite,
                S::Partial,
                WIM_PROVIDER,
                "Deletes, renames, adds and replaces files and makes folders inside the images of a WIM in one file with stored, XPRESS or LZX data. Kept data and the other images are copied as they are stored. A split, solid or LZMS file, one marked read-only and one with damage is read only, and the images themselves cannot be added, removed or renamed.",
            ),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "The encrypted ESD files of Windows Update are named and refused: their key is not in the file. A file encrypted by EFS is listed and left out of an extraction.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The format has no encryption of its own.",
            ),
            feature(
                F::SolidStreams,
                S::Partial,
                &[],
                "Solid resources, as ESD files have them, are read and not written. Files are listed in the order of their data, so a test or an extraction decodes each chunk once.",
            ),
            feature(
                F::Volumes,
                S::Partial,
                &[],
                "A split image (name.swm, name2.swm, …) opens from any of its parts: the others are found by name beside it, or chosen with Choose File… or `--sidecar`. A missing part, and one of another image or place, is named. Split images are read and not written.",
            ),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments; an image's description is shown in Info.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Extraction restores modification times when asked, makes hard links again, and makes symbolic links and junctions whose target stays inside the destination. It reports the others, other reparse points and EFS files as left out. A save keeps the times, attributes, security descriptors, alternate data streams, hard links and reparse points of what it keeps; a renamed file loses its short name.",
            ),
        ],
        codecs: &[
            wim_codec(
                "stored",
                S::Partial,
                "Data stored as it is, also chunk by chunk where compression did not make it smaller.",
            ),
            wim_codec(
                "xpress",
                S::Partial,
                "XPRESS with Huffman codes, in chunks of 4 to 64 KiB. A new file has chunks of 32 KiB; an edited one keeps its own.",
            ),
            wim_codec(
                "lzx",
                S::Partial,
                "LZX in chunks of 32 KiB to 2 MiB. A new file has chunks of 32 KiB; an edited one keeps its own.",
            ),
            wim_codec(
                "lzms",
                S::Unsupported,
                "LZMS in chunks of 32 KiB to 1 GiB, within the memory allowed.",
            ),
        ],
        pending: &[],
        boundary: "WIM, split WIM and ESD files, without mounting them and without Windows or administrator rights; see [Windows images](wim.md). Virtual disks with Windows on them are disk images.",
    },
    FormatRecord {
        id: "lha",
        label: "LHA archive",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[11],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["lzh", "lha", "lzs", "pma"],
        provider: Some(LHA_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                LHA_PROVIDER,
                "Member headers of LHA, LArc and PMarc at the start of the file, levels 0 through 3. PMarc and unknown methods need a matching header checksum. A self-extracting program opens like the archive in it.",
            ),
            offered(
                O::List,
                S::Partial,
                LHA_PROVIDER,
                "LHA, LZH, LZS and PMA, read in process without a temporary copy. MS-DOS and Windows names default to code page 932, Mac names to that or Mac Roman. Other names are read as UTF-8, or else as code page 437 until another encoding is chosen. A file of MacLHA is its data fork, with a `._` item for the rest.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                LHA_PROVIDER,
                "Original names and sizes, compression method, header level, CRC-16, comments, timestamps, Unix modes, numeric user and group IDs, link targets and Finder information when present.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                LHA_PROVIDER,
                "Read, preview and hash one member at a time. Check its decoded length and CRC-16 before reporting success. A file whose method is not read is listed, and the others stay usable.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                LHA_PROVIDER,
                "Files, folders and symbolic links through the shared placement, link and collision policy.",
            ),
            not_offered(
                O::TransformedExport,
                S::Unsupported,
                &[],
                "LHA stores each member's bytes; there is no other representation to export.",
            ),
            offered(
                O::Test,
                S::Partial,
                LHA_PROVIDER,
                "Read each selected member again and verify its decoded length and CRC-16.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(
                O::Repair,
                S::Unsupported,
                &[],
                "Damaged files are not repaired. The others can be read.",
            ),
        ],
        features: LHA_FEATURES,
        codecs: &[
            package_codec("lh0", "Stored."),
            package_codec(
                "lh1",
                "LZHUF with adaptive codes and a 4 KiB window, decoded by delharc.",
            ),
            package_codec("lh4", "LZHUFF with a 4 KiB window, decoded by delharc."),
            package_codec("lh5", "LZHUFF with an 8 KiB window, decoded by delharc."),
            package_codec("lh6", "LZHUFF with a 32 KiB window, decoded by delharc."),
            package_codec("lh7", "LZHUFF with a 64 KiB window, decoded by delharc."),
            package_codec("lhx", "LZHUFF with a 512 KiB window, decoded by delharc."),
            package_codec(
                "lhark",
                "LHARK's own method, which its files call -lh7-, decoded by ArcForge. The CRC-16 decides which of the two a file has.",
            ),
            package_codec(
                "lzs",
                "Early LArc, with a 2 KiB window, decoded by delharc.",
            ),
            package_codec(
                "larc-lz4",
                "-lz4- of LArc, stored. This is not the LZ4 of other formats.",
            ),
            package_codec("lz5", "LArc 3, with a 4 KiB window, decoded by delharc."),
            package_codec("pm0", "PMarc, stored."),
            package_codec("pm1", "PMarc 1, with a 16 KiB window, decoded by delharc."),
            package_codec("pm2", "PMarc 2, with an 8 KiB window, decoded by delharc."),
        ],
        pending: &[],
        boundary: "Archives of LHA, LArc, PMarc, LHARK and MacLHA. Methods `-lh2-`, `-lh3-` and unknown ones are named and not read. See [LHA archives](lha.md).",
    },
    FormatRecord {
        id: "arj",
        label: "ARJ",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[11],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["arj"],
        provider: Some(ARJ_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                ARJ_PROVIDER,
                "A main header whose size and CRC-32 are right, at the start of the file or after the program of a self-extracting archive.",
            ),
            offered(
                O::List,
                S::Partial,
                ARJ_PROVIDER,
                "Files and folders from their headers, each compared with its CRC-32. Names have no recorded encoding, so the user can choose one. A list that ends at damage says so. The files of all chapters are in one list.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                ARJ_PROVIDER,
                "Sizes, methods, CRC-32, times, DOS attributes or Unix permissions, the host system, the version of ARJ, the volumes and the comments. Extended headers are counted and not read.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                ARJ_PROVIDER,
                "Methods 0 to 4, one file at a time, each compared with its size and CRC-32. A text file keeps its line ends as stored.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                ARJ_PROVIDER,
                "Files and folders through the shared placement and collision policy. A file that is not read is left out and reported.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                ARJ_PROVIDER,
                "Read each selected file and compare its size and CRC-32. An archive cut off or damaged after its last listed file is reported as damaged.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: ARJ_FEATURES,
        codecs: &[
            package_codec("stored", "Method 0."),
            package_codec("arj1", "Method 1, Huffman codes."),
            package_codec("arj2", "Method 2, Huffman codes."),
            package_codec("arj3", "Method 3, Huffman codes."),
            package_codec("arj4", "Method 4, without Huffman codes."),
        ],
        pending: &[],
        boundary: "Archives in one file, in volumes or after a program. Files encrypted with GOST and chapters are listed as open work in the [research](research/legacy-archives.md). See [ARJ archives](arj.md).",
    },
    FormatRecord {
        id: "chm",
        label: "Compiled HTML Help",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[11],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["chm"],
        provider: Some(CHM_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                CHM_PROVIDER,
                "The ITSF signature and a version number at the start. Versions 2 and 3 are read; another version is refused by name.",
            ),
            offered(
                O::List,
                S::Partial,
                CHM_PROVIDER,
                "Pages, pictures and other files in folders, with UTF-8 names. The streams of the help viewer are counted and not listed. Files on a page of the list that no other page leads to are listed and reported as damage.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                CHM_PROVIDER,
                "Sizes, the title, the first page, the program that wrote the file and its language. The format has no dates, permissions or comments.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                CHM_PROVIDER,
                "Stored and LZX files. A compressed file is read from the last point in front of it where the decoder starts anew.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                CHM_PROVIDER,
                "Files and folders through the shared placement and collision policy. A file that is not read is left out and reported.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                CHM_PROVIDER,
                "Decode each selected file. The format has no checksum, and the report says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: CHM_FEATURES,
        codecs: &[
            package_codec("stored", "Section 0."),
            package_codec("lzx", "Section 1, one LZX stream with a reset table."),
        ],
        pending: &[],
        boundary: "Read-only. The table of contents, the index and links between pages are not used. HXS is another container with its own record. See [CHM help files](chm.md).",
    },
    pending(
        "hxs",
        "Microsoft Help 2",
        11,
        &[],
        &[6],
        "No sample with a clear license was found, so nothing was read. See [old archives and classic Mac files](research/legacy-archives.md).",
    ),
    FormatRecord {
        id: "pe",
        label: "Windows program resources",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[13],
        further_matrix_rows: &[MATRIX_ROWS[15]],
        aliases: &["exe", "dll", "sys", "sfx"],
        extensions: &[],
        provider: Some(OBJECT_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                OBJECT_PROVIDER,
                "PE32 and PE32+ signatures at the position specified by the DOS header.",
            ),
            offered(
                O::List,
                S::Partial,
                OBJECT_PROVIDER,
                "Sections, overlay and resources by type, name or ID, and language.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                OBJECT_PROVIDER,
                "Record identities, physical offsets and resource languages and conversion inputs. No signature validation.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                OBJECT_PROVIDER,
                "Preview and hash the selected view without starting the program.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                OBJECT_PROVIDER,
                "Export the stored bytes. Repeated names keep separate entry IDs and share the output collision rules.",
            ),
            offered(
                O::TransformedExport,
                S::Partial,
                OBJECT_PROVIDER,
                "Separate ICO, CUR, BMP, numbered strings and fixed version fields with the original resource IDs.",
            ),
            offered(
                O::Test,
                S::Partial,
                OBJECT_PROVIDER,
                "Check structure and lengths and read the payloads. There is no per-section integrity claim.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: OBJECT_FEATURES,
        codecs: &[package_codec("stored", "Raw section and resource bytes.")],
        pending: &[],
        boundary: "Standard PE images, with checked embedded ZIP windows under Open As. Signed and unsigned images stay read-only. See [Object files](object-files.md).",
    },
    FormatRecord {
        id: "object-files",
        label: "ELF, Mach-O, COFF and TE sections",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[14],
        further_matrix_rows: &[],
        aliases: &["elf", "mach-o", "coff", "te"],
        extensions: &[],
        provider: Some(OBJECT_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                OBJECT_PROVIDER,
                "ELF and Mach-O headers, standard COFF objects and UEFI terse images.",
            ),
            offered(
                O::List,
                S::Partial,
                OBJECT_PROVIDER,
                "File-backed sections, with separate roots for the slices of a universal binary.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                OBJECT_PROVIDER,
                "Record identities, physical offsets and section identifiers. No signature validation.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                OBJECT_PROVIDER,
                "Preview and hash the selected view without starting the program.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                OBJECT_PROVIDER,
                "Export the stored bytes. Repeated names keep separate entry IDs and share the output collision rules.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                OBJECT_PROVIDER,
                "Check structure and lengths and read the payloads. There is no per-section integrity claim.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: OBJECT_FEATURES,
        codecs: &[package_codec("stored", "Raw section and resource bytes.")],
        pending: &[],
        boundary: "Ordinary section tables only. No linking, disassembly or reconstruction of loadable files. See [Object files](object-files.md).",
    },
    FormatRecord {
        id: "msi",
        label: "Windows Installer database or merge module",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[16],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["msi", "msm"],
        provider: Some(COMPOUND_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                COMPOUND_PROVIDER,
                "The compound file signature and Windows Installer database class ID. The file extension does not determine the format.",
            ),
            offered(
                O::List,
                S::Partial,
                COMPOUND_PROVIDER,
                "Files by target path from the Directory, Component, File and Media tables, alongside raw structured storage. A merge module uses MergeModule.CABinet.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                COMPOUND_PROVIDER,
                "Synthetic JSON views of the Registry, ServiceInstall, Environment, Shortcut and CustomAction tables identify their source. No installation code runs.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                COMPOUND_PROVIDER,
                "Embedded and neighboring cabinets, explicitly chosen loose files and the original compound streams. Missing sources are identified per file.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                COMPOUND_PROVIDER,
                "Static payloads, original streams and labeled table views are separate selections. Target names use long names. Installation properties and transforms are not applied.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                COMPOUND_PROVIDER,
                "Check table links, storage, media, decoded lengths and any cabinet block checksums. No installer signature verification.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "No encrypted payloads.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "No encrypted tables.",
            ),
            feature(
                F::SolidStreams,
                S::Partial,
                &[],
                "Cabinet files can share compressed folders.",
            ),
            feature(
                F::Volumes,
                S::Unsupported,
                &[],
                "Individual media cabinets only. Split cabinets are not joined.",
            ),
            feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Original raw streams and target names remain available. No registry, service or permission changes are applied.",
            ),
        ],
        codecs: &[
            cab_codec(
                "stored",
                S::Partial,
                S::Unsupported,
                &[],
                "Compound streams, cabinet blocks and loose files.",
            ),
            cab_codec(
                "mszip",
                S::Partial,
                S::Unsupported,
                &[],
                "MSZIP blocks in a single media cabinet.",
            ),
            cab_codec(
                "lzx",
                S::Partial,
                S::Unsupported,
                &[],
                "LZX folders in a single media cabinet.",
            ),
            cab_codec(
                "quantum",
                S::Partial,
                S::Unsupported,
                &[],
                "Quantum folders in a single media cabinet.",
            ),
        ],
        pending: &[],
        boundary: "Static MSI and MSM reading only. See [Windows Installer](compound-storage.md#windows-installer).",
    },
    FormatRecord {
        id: "nsis",
        label: "NSIS installer",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[17],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(PACKAGE_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                PACKAGE_PROVIDER,
                "The Nullsoft first header at the end of a PE image. Open As keeps the enclosing program available.",
            ),
            offered(
                O::List,
                S::Partial,
                PACKAGE_PROVIDER,
                "Every data block of NSIS 3 installers, Unicode and ANSI, and of ANSI ones of NSIS 2, with the paths from the file records. The header and data without a record are under Installer data.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                PACKAGE_PROVIDER,
                "Paths with their variables, dates, languages, the instruction offset in Header.bin and the data block. Names in ANSI installers can be read in another encoding.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                PACKAGE_PROVIDER,
                "Read individual file contents or the decoded header. Solid blocks decode from the beginning.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                PACKAGE_PROVIDER,
                "Copy the file data by entry ID without running the setup program. The uninstaller is put together from the program and its data. Duplicate destinations stay distinct.",
            ),
            not_offered(
                O::TransformedExport,
                S::Unsupported,
                &[],
                "No original script recovery.",
            ),
            offered(
                O::Test,
                S::Partial,
                PACKAGE_PROVIDER,
                "Check the installer CRC32 on open, if there is one, complete data frames and file offsets. There is no separate per-file checksum.",
            ),
            not_offered(O::Create, S::Unsupported, &[], PACKAGE_CREATE),
            not_offered(O::Rewrite, S::Unsupported, &[], PACKAGE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &setup_features(
            feature(
                F::Volumes,
                S::Unsupported,
                &[],
                "Only a self-contained setup file.",
            ),
            "Static relative paths and file content only. No installer actions or permission changes.",
        ),
        codecs: &[
            package_codec("stored", "Uncompressed blocks."),
            package_codec("deflate", "NSIS zlib, per block and solid."),
            package_codec(
                "bzip2",
                "NSIS bzip2, which has no checksums, per block and solid.",
            ),
            package_codec("lzma", "NSIS LZMA without filters, per block and solid."),
        ],
        pending: &[],
        boundary: "The script is read and never run, so folders that only the installer knows keep the name of their variable. Unicode builds of NSIS 2 and changed builds with another header layout are named and not read. See [Installer files](installer-files.md#nsis).",
    },
    FormatRecord {
        id: "inno",
        label: "Inno Setup installer",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[18],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(PACKAGE_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                PACKAGE_PROVIDER,
                "The PE resource points to the setup index. Open As keeps the enclosing program available.",
            ),
            offered(
                O::List,
                S::Partial,
                PACKAGE_PROVIDER,
                "Every file whose data is in the installer, with the constant that setup replaces as its first folder. Files with conditions are listed. Shortcuts, registry entries and other actions are counted in Info.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                PACKAGE_PROVIDER,
                "Application name and version. For a file its destination, conditions, version, modification time and SHA-1 or SHA-256.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                PACKAGE_PROVIDER,
                "Decode the selected file and undo the filter for programs. Files in a solid chunk require decoding from its beginning.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                PACKAGE_PROVIDER,
                "Copy file data by entry ID without running the setup program. Duplicate names stay distinct.",
            ),
            not_offered(
                O::TransformedExport,
                S::Unsupported,
                &[],
                "No setup script export.",
            ),
            offered(
                O::Test,
                S::Partial,
                PACKAGE_PROVIDER,
                "Check table CRC32 values on open and compare file bytes against their recorded SHA-1 or SHA-256 digests.",
            ),
            not_offered(O::Create, S::Unsupported, &[], PACKAGE_CREATE),
            not_offered(O::Rewrite, S::Unsupported, &[], PACKAGE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Partial,
                &[],
                "ARC4 up to 6.3 and XChaCha20 from 6.4 on. The setup data has a value to check the password with.",
            ),
            feature(
                F::HeaderEncryption,
                S::Partial,
                &[],
                "The full encryption of 6.5 and later. The list needs the password.",
            ),
            feature(
                F::SolidStreams,
                S::Partial,
                &[],
                "Files can share one compressed chunk. A later file requires decoding its prefix.",
            ),
            feature(
                F::Volumes,
                S::Partial,
                &[],
                "Data files beside the setup program, NAME-1.bin and on or NAME-1a.bin and on, through the volume resolver.",
            ),
            feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "File names, content and modification times. A time without a zone is shown as it is stored. No setup actions.",
            ),
        ],
        codecs: &[
            package_codec("stored", "Uncompressed chunks."),
            package_codec("deflate", "Zlib streams in independent and solid chunks."),
            package_codec("bzip2", "Bzip2 chunks."),
            package_codec("lzma", "LZMA, independent or solid, with any dictionary."),
            package_codec("lzma2", "LZMA2, independent or solid, with any dictionary."),
        ],
        pending: &[],
        boundary: "Installers of Inno Setup 5.5.0 to 7.1.1. Files that the compiler of 6.0.5 wrote confirm the reader. The other versions are tested with installers that the tests write. Older versions and modified editions are refused by name. Scripts are not read, and nothing runs. See [Installer files](installer-files.md#inno-setup).",
    },
    FormatRecord {
        id: "installshield-cab",
        label: "InstallShield Cabinet",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[19],
        further_matrix_rows: &[],
        aliases: &["hdr"],
        extensions: &[],
        provider: Some(INSTALLSHIELD_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "The ISc( signature at the start of data1.hdr or of a volume. A Microsoft cabinet has the same .cab extension and another signature.",
            ),
            offered(
                O::List,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Files in their file groups and folders. Names before version 17 have no recorded encoding, so the user can choose one. A file that lies beside the cabinet, and one whose volume is missing, says so.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Sizes, times without a time zone, DOS attributes, the MD5 and the volumes of each file, and the version of the cabinet.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Stored, compressed and obfuscated files, one at a time, each compared with its size and with its MD5 when it has one. A file with flags that ArcForge does not know, as an encrypted one can have, is named and not read.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Files and folders through the shared placement and collision policy.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Decode each selected file and compare its size and its MD5. Cabinets from before version 5 have no MD5, and the report says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: INSTALLSHIELD_CAB_FEATURES,
        codecs: &[
            package_codec("stored", "Files without the compression flag."),
            package_codec(
                "deflate",
                "Chunks of raw Deflate with their lengths, and the one stream without lengths of some old cabinets.",
            ),
        ],
        pending: &[],
        boundary: "Real cabinets of version 5, of version 7 and from before version 5 were tested. For version 17 there is a test file that no InstallShield program made. Versions 6, 8 to 16 and from 18 on are read when their records fit, and no sample of them was tested. See [InstallShield files](installshield.md).",
    },
    FormatRecord {
        id: "installshield-z",
        label: "InstallShield 3",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[19],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(INSTALLSHIELD_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "The signature of InstallShield 3 at the start of the file. A Unix compress file has the same .Z extension and another signature.",
            ),
            offered(
                O::List,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Files in their folders, and empty folders. Names have no recorded encoding, so the user can choose one. A list that ends at a damaged record says so.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Sizes, times without a time zone, DOS attributes, the method of each file and when the archive was made.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Stored and compressed files, one at a time, each compared with its size.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Files and folders through the shared placement and collision policy.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Decode each selected file and compare its size. The format has no checksum, and the report says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: INSTALLSHIELD_Z_FEATURES,
        codecs: &[
            package_codec("stored", "Files with the flag 0x10."),
            package_codec(
                "pkware-dcl",
                "The implode method of the PKWARE Data Compression Library.",
            ),
        ],
        pending: &[],
        boundary: "Archives in one volume. See [InstallShield files](installshield.md).",
    },
    FormatRecord {
        id: "installshield-setup",
        label: "InstallShield installer",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[19],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(INSTALLSHIELD_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Files after the last section of a PE program, in one of five layouts: ISSetupStream, InstallShield, PackageForTheWeb, a list with coded names and a plain list. Open As keeps the program itself available.",
            ),
            offered(
                O::List,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "The files with their names. Names of the InstallShield layout and of the plain list have no recorded encoding, so the user can choose one. Coded names are not known, so those files have numbers.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "The layout, where the files start in the program, and the stored size of each file. These setups record no dates. A zlib stream does not say its unpacked size.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Stored files, files coded with their name, and zlib streams, one at a time. An MSI package, a cabinet or a .Z archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Copy the files through the shared placement and collision policy, without running the setup program.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                INSTALLSHIELD_PROVIDER,
                "Decode each selected file. A zlib stream has an Adler-32, which is compared. Other files have no checksum, and the report says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: INSTALLSHIELD_SETUP_FEATURES,
        codecs: &[
            package_codec(
                "stored",
                "Files as they are, and files coded with their name.",
            ),
            package_codec("deflate", "Zlib streams."),
        ],
        pending: &[],
        boundary: "Real programs of the layouts ISSetupStream, PackageForTheWeb, coded list and plain list were tested. For the InstallShield layout there is a test file that no InstallShield program made. 16-bit programs are not read. A compiled setup script inside is a file like the others. See [InstallShield files](installshield.md).",
    },
    FormatRecord {
        id: "wise",
        label: "Wise installer",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[20],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(INSTALLER_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                INSTALLER_PROVIDER,
                "The header of Wise after a PE program or a 16-bit Windows program, which has the length of the whole file. Open As keeps a PE program itself available.",
            ),
            offered(
                O::List,
                S::Partial,
                INSTALLER_PROVIDER,
                "The files under the paths that the script of the installer gives them. A file that it does not name keeps its number, under Installer data. Paths have no recorded encoding, so the user can choose one.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                INSTALLER_PROVIDER,
                "The path as the script has it, sizes and times without a time zone.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                INSTALLER_PROVIDER,
                "Stored and Deflate files, one at a time. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                INSTALLER_PROVIDER,
                "Copy the files through the shared placement and collision policy, without running the installer.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                INSTALLER_PROVIDER,
                "Decode each selected file and compare its CRC-32.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: WISE_FEATURES,
        codecs: &[
            package_codec("stored", "Files as they are."),
            package_codec("deflate", "Files of the ZIP."),
        ],
        pending: &[],
        boundary: "Installers whose files are ZIP entries. Five real ones were tested, one of them behind a 16-bit program. The older form without ZIP records is refused by name; no sample of it with clear terms was found. See [Setup programs](setup-programs.md#wise).",
    },
    pending(
        "setup-factory",
        "Setup Factory installer",
        20,
        &[],
        &[6],
        "Versions 8 to 10 share a layout that was read from one installer, which is not enough evidence. Versions 3.1 to 7 have no sample. See [installers](research/installers.md).",
    ),
    FormatRecord {
        id: "createinstall",
        label: "CreateInstall installer",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[20],
        further_matrix_rows: &[],
        aliases: &["gentee"],
        extensions: &[],
        provider: Some(INSTALLER_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                INSTALLER_PROVIDER,
                "The record of the launcher in a PE program, which has its own offset, and the archive that it gives. Open As keeps the program itself available.",
            ),
            offered(
                O::List,
                S::Partial,
                INSTALLER_PROVIDER,
                "The files in their folders. Names have no recorded encoding, so the user can choose one.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                INSTALLER_PROVIDER,
                "Sizes, times, attributes, the version of each file and when the setup was made.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                INSTALLER_PROVIDER,
                "Stored and LZGE files, also when several share a solid block. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                INSTALLER_PROVIDER,
                "Copy the files through the shared placement and collision policy, without running the installer.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                INSTALLER_PROVIDER,
                "Decode each selected file and compare its CRC-32.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: CREATEINSTALL_FEATURES,
        codecs: &[
            package_codec("stored", "Blocks as they are."),
            package_codec("lzge", "The LZ77 method of the Gentee language."),
        ],
        pending: &[],
        boundary: "Setups with a GEA 2 archive. One real setup of CreateInstall 8 was tested. A GEA 1 archive, a setup of 2003, PPMd, a password and several volumes are refused by name; of these, only a setup of 2003 was at hand. See [Setup programs](setup-programs.md#createinstall).",
    },
    pending(
        "vise",
        "Installer VISE",
        20,
        &[],
        &[6],
        "Two open programs agree on two Mac installers; ArcForge has no reader yet. Installers for Windows have no sample. See [installers](research/installers.md).",
    ),
    FormatRecord {
        id: "install4j",
        label: "install4j installer",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[21],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(INSTALLER_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                INSTALLER_PROVIDER,
                "The table of the launcher after a PE program, or a shell script that states the length of its data. Open As keeps the program itself available.",
            ),
            offered(
                O::List,
                S::Partial,
                INSTALLER_PROVIDER,
                "The installed files and folders under the paths that they get, and the files of the launcher under Installer data. The license key in the table is not shown.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                INSTALLER_PROVIDER,
                "The system, the data file that each file is in, sizes and times without a time zone.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                INSTALLER_PROVIDER,
                "Files of ZIP data, also when the ZIP is compressed again with LZMA. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                INSTALLER_PROVIDER,
                "Copy the files through the shared placement and collision policy, without running the installer.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                INSTALLER_PROVIDER,
                "Decode each selected file and compare its CRC-32. The data after a Windows launcher has a CRC-32 of its own, which is compared when the installer is opened. The runtime archive after a shell script has none, and the report says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: INSTALL4J_FEATURES,
        codecs: &[
            package_codec("stored", "Files as they are."),
            package_codec("deflate", "Files of the ZIP."),
            package_codec("lzma", "A ZIP that is compressed as a whole."),
        ],
        pending: &[],
        boundary: "Installers of versions 7, 10 and 13 for Windows and Unix were tested. A macOS installer is a disk image, and its .dat files open as the ZIP files they are. A password and pack200 are refused by name; no sample of either was found. See [Setup programs](setup-programs.md#install4j).",
    },
    FormatRecord {
        aliases: &["joliet", "rock ridge"],
        operations: OPTICAL_OPERATIONS,
        codecs: &[
            package_codec("stored", "File extents read in place."),
            package_codec(
                "deflate",
                "zisofs blocks recorded by Rock Ridge ZF entries.",
            ),
        ],
        ..volume(
            Level::Pro,
            "iso9660",
            "ISO 9660 image",
            22,
            &["iso"],
            "ISO 9660 with Joliet, the ISO 9660:1999 descriptor, Rock Ridge names, modes, owners, times, links, devices and relocated directories, zisofs and multi-extent files. A Rock Ridge name that is not UTF-8 needs an encoding. Interleaved and Rock Ridge sparse files are marked and not read; associated files are not listed. Boot images, the partition tables of a hybrid image and other file systems of the disc are views under Open As. ISO writing needs its own decision. See [Disk images](disk-images.md#optical-images-106).",
        )
    },
    FormatRecord {
        operations: OPTICAL_OPERATIONS,
        ..volume(
            Level::Pro,
            "udf",
            "UDF image",
            22,
            &[],
            "UDF 1.02 to 2.60 on type 1 partitions and the UDF 2.50 metadata partition, with short and long allocation descriptors, embedded data and symbolic links. No virtual (VAT) or sparable partitions, ICB strategy 4096 or extended allocation descriptors. A bridge disc opens as UDF when it has no Rock Ridge names or when only UDF has a file as a whole; otherwise UDF is a view under Open As. See [Disk images](disk-images.md#optical-images-106).",
        )
    },
    FormatRecord {
        features: SIDECAR_FEATURES,
        ..disc(
            "cue",
            "CUE sheet",
            // The BIN files open through their sheet; alone they are data.
            &["cue"],
            "BINARY and MOTOROLA files with AUDIO, CDG, MODE1/2048, MODE1/2352, MODE2/2336, MODE2/2352, CDI/2336 and CDI/2352 tracks, PREGAP and POSTGAP. The files must be beside the sheet. CDG tracks yield audio and separate raw subchannels. WAVE and AIFF files with 16-bit stereo sound at 44.1 kHz. No MP3, FLAC or other compressed sound. See [Disk images](disk-images.md#disc-images-with-tracks-106).",
        )
    },
    disc(
        "nrg",
        "Nero image",
        &["nrg"],
        "Nero 5.5 and later (NER5) and older (NERO) images, disc at once or track at once, with 2048-, 2336- and 2352-byte sectors and 96 subchannel bytes. See [Disk images](disk-images.md#disc-images-with-tracks-106).",
    ),
    FormatRecord {
        features: SIDECAR_FEATURES,
        ..disc(
            "mds",
            "Alcohol 120% image",
            // An MDF opens through its descriptor; .mdf also names databases.
            &["mds"],
            "MDS version 1 descriptors with one or more MDFs, CD sessions and DVD data, with 2048-, 2324-, 2336- and 2352-byte sectors and 96 interleaved subchannel bytes. No MDS version 2 (MDX). See [Disk images](disk-images.md#disc-images-with-tracks-106).",
        )
    },
    FormatRecord {
        features: SIDECAR_FEATURES,
        codecs: &[
            package_codec("stored", "Stored chunks and zero chunks."),
            package_codec("deflate", "zlib chunks."),
            package_codec(
                "bzip2",
                "bzip2 chunks, whose stream signature UltraISO overwrites.",
            ),
        ],
        ..disc(
            "isz",
            "ISZ image",
            &["isz"],
            "ISZ version 1 with 2048-byte sectors and stored, zero, zlib and bzip2 chunks. Split images start at .isz with .i01, .part01.isz or .part001.isz. No encrypted images. See [Disk images](disk-images.md#disc-images-with-tracks-106).",
        )
    },
    disc(
        "cd-sectors",
        "Raw CD sectors",
        // BIN and IMG are names for everything.
        &[],
        "Sectors of 2352 bytes, with or without 96 subchannel bytes, without a file that describes them. The data tracks are found by their sectors, and all sound is one track. See [Disk images](disk-images.md#disc-images-with-tracks-106).",
    ),
    partition(
        Level::Ultimate,
        "mbr",
        "MBR partition table",
        &[],
        "512-byte sectors. Primary partitions and one linked extended table. See [Disk images](disk-images.md).",
    ),
    partition(
        Level::Ultimate,
        "gpt",
        "GUID partition table",
        &[],
        "Version 1.0 with 512-byte or 4 KiB sectors and any number of entries. The first header decides; a backup that is lost, moved or different is a warning, and it replaces a first header that is lost. The other table of a hybrid disk or ISO image is a view under Open As. See [Disk images](disk-images.md#partition-tables-115).",
    ),
    partition(
        Level::Ultimate,
        "apm",
        "Apple partition map",
        &[],
        "Big-endian driver descriptor, an initial self-description and ASCII names. Free space stays out of the list. The map of a hybrid ISO image is a view under Open As.",
    ),
    partition(
        Level::Pro,
        "el-torito",
        "El Torito boot images",
        &[],
        "Choose this view in Open As on an ISO image that a computer can start from. The length of a boot image comes from the file or partition at its place; without one, only the part that a computer loads is shown. See [Disk images](disk-images.md#optical-images-106).",
    ),
    partition(
        Level::Pro,
        "disc-sessions",
        "Earlier disc sessions",
        &[],
        "Choose this view in Open As on an image of a disc that was written in several sessions. The last session opens by default. Each entry here is the disc as it was after an earlier one, and opens with its files. See [Disk images](disk-images.md#discs-with-several-sessions-1135).",
    ),
    partition(
        Level::Ultimate,
        "raw-disk",
        "Raw disk image",
        &["img"],
        "Choose the original disk explicitly to export its full byte range.",
    ),
    image(
        Level::Ultimate,
        "vdi",
        "VirtualBox disk image",
        &["vdi"],
        "Standalone VDI 1.1 fixed and dynamic base disks without per-block headers. See [Disk images](disk-images.md).",
    ),
    image(
        Level::Ultimate,
        "vhd",
        "Virtual hard disk",
        &["vhd"],
        "Standalone VHD 1.0 fixed or dynamic. Sector bitmaps determine which bytes belong to the guest.",
    ),
    image(
        Level::Ultimate,
        "vhdx",
        "Hyper-V disk image",
        &["vhdx"],
        "Clean standalone VHDX version 1, fixed or dynamic, with 512-byte or 4 KiB logical sectors. No log replay.",
    ),
    FormatRecord {
        features: SIDECAR_FEATURES,
        codecs: PACKED_RANGES,
        ..image(
            Level::Ultimate,
            "vmdk",
            "VMware disk image",
            &["vmdk"],
            "Sparse, stream-optimized, flat and split disks and the sparse extents of ESX servers, with their descriptor in the file or beside it, and disks with a parent. The parts are beside the image, or in the same folder of an archive. No SESPARSE extents and no links to physical disks. See [Disk images](disk-images.md#virtual-disks-107).",
        )
    },
    FormatRecord {
        features: SIDECAR_FEATURES,
        codecs: PACKED_RANGES,
        ..image(
            Level::Ultimate,
            "qcow",
            "QCOW disk image",
            &["qcow"],
            "QEMU version 1 disks, also with compressed clusters or a backing file. No encrypted disks.",
        )
    },
    FormatRecord {
        features: SIDECAR_FEATURES,
        codecs: &[
            DISK_RANGES[0],
            package_codec("deflate", "Clusters compressed with zlib."),
            package_codec("zstd", "Clusters compressed with Zstandard."),
        ],
        ..image(
            Level::Ultimate,
            "qcow2",
            "QCOW2 disk image",
            &["qcow2"],
            "The active disk of version 2 and 3, with compressed clusters, extended L2 entries, reference counts of any width, backing files and an external data file. Info names the snapshots. No encrypted disks. See [Disk images](disk-images.md#virtual-disks-107).",
        )
    },
    pending(
        "xva",
        "Xen virtual appliance",
        25,
        &["xva"],
        &[6],
        "The TAR members are readable separately. Combining chunk sequences into verified virtual disks remains pending.",
    ),
    FormatRecord {
        matrix_row: MATRIX_ROWS[26],
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                DISK_PROVIDER,
                "Inspect the UDIF trailer before considering a stream at offset zero.",
            ),
            offered(
                O::List,
                S::Partial,
                DISK_PROVIDER,
                "Show one logical disk after checking the data fork and resource ranges.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                DISK_PROVIDER,
                "Show encoding, stored bytes and logical size.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                DISK_PROVIDER,
                "Decode one bounded chunk at a time. Return zeros for skipped sectors.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                DISK_PROVIDER,
                "Export the disk or open its partition table or file system.",
            ),
            not_offered(
                O::TransformedExport,
                S::Unsupported,
                &[],
                "Open As can expose the original image bytes separately.",
            ),
            offered(
                O::Test,
                S::Partial,
                DISK_PROVIDER,
                "Check block maps, the data fork and allocated sectors by CRC-32. No signature check.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        codecs: &[
            package_codec("stored", "UDRO and literal chunks."),
            package_codec("deflate", "UDZO with zlib streams."),
            package_codec("bzip2", "UDBZ chunks."),
            package_codec("lzfse", "ULFO with LZFSE v2, LZVN or literal blocks."),
            package_codec("lzma2", "ULMO with XZ streams."),
        ],
        features: DMG_FEATURES,
        ..partition(
            Level::Pro,
            "dmg",
            "DMG (UDIF)",
            &["dmg", "udif"],
            "Read single-segment UDIF v4 with XML block maps and CRC-32, and encrypted images with their password. No multi-part, sparse or legacy resource forks. The [file system](disk-images.md) has its own support limits.",
        )
    },
    volume(
        Level::Ultimate,
        "fat",
        "FAT volume",
        27,
        &["fat"],
        "FAT12, FAT16 and FAT32 with long names. A short name that is not ASCII needs an encoding. A volume that was not unmounted cleanly opens with a warning, and an item that cannot be read is marked. See [Disk images](disk-images.md#fat-1105).",
    ),
    FormatRecord {
        codecs: NTFS_CODECS,
        ..volume(
            Level::Ultimate,
            "ntfs",
            "NTFS volume",
            27,
            &["ntfs"],
            "NTFS 1.2 to 3.1 with sectors to 4 KiB and clusters to 2 MiB: hard links, symbolic links and junctions, compressed and sparse files, files compressed by Windows, and attribute lists. Short names and alternate streams are in Info. Encrypted files and those whose data is elsewhere are marked. The log is not replayed. See [Disk images](disk-images.md#ntfs-1098).",
        )
    },
    volume(
        Level::Ultimate,
        "ext2",
        "ext2 volume",
        27,
        &["ext2"],
        "Revisions 0 and 1 with blocks to 64 KiB, links, special files and extended attributes. See [Disk images](disk-images.md#ext2-ext3-and-ext4-1097).",
    ),
    volume(
        Level::Ultimate,
        "ext3",
        "ext3 volume",
        27,
        &["ext3"],
        "Read as ext2. The journal is not replayed: a volume that was not unmounted cleanly opens with a warning.",
    ),
    volume(
        Level::Ultimate,
        "ext4",
        "ext4 volume",
        27,
        &["ext4"],
        "Read as ext3, with extents, inline data, clusters, large and indexed folders, and checksums of the metadata. Encrypted files are marked. An unknown feature that changes how files are read is named. See [Disk images](disk-images.md#ext2-ext3-and-ext4-1097).",
    ),
    volume(
        Level::Ultimate,
        "xfs",
        "XFS volume",
        27,
        &[],
        "Versions 4 and 5, with checksums of the metadata on version 5. Folders and extents in all their forms, holes, shared extents and extended attributes. The log is not replayed: a volume that was not unmounted cleanly opens with a warning. Files in the area for real time are marked. See [Disk images](disk-images.md#xfs-1143).",
    ),
    FormatRecord {
        codecs: BTRFS_CODECS,
        features: PARTITION_SET_FEATURES,
        operations: BTRFS_OPERATIONS,
        ..volume(
            Level::Ultimate,
            "btrfs",
            "Btrfs volume",
            27,
            &[],
            "The subvolume that Linux mounts, with the subvolumes and snapshots in it as folders. All checksums, compressed files and all profiles. A volume over several devices opens when they are partitions of one image. The log is not replayed. See [Disk images](disk-images.md#btrfs-1144).",
        )
    },
    FormatRecord {
        codecs: BTRFS_CODECS,
        features: PARTITION_SET_FEATURES,
        operations: BTRFS_OPERATIONS,
        ..volume(
            Level::Ultimate,
            "btrfs-subvolumes",
            "Btrfs subvolumes",
            27,
            &[],
            "Choose this view in Open As on a Btrfs volume that shows one subvolume. It has all of them in their folders. See [Disk images](disk-images.md#btrfs-1144).",
        )
    },
    FormatRecord {
        operations: HFS_OPERATIONS,
        features: APPLE_VOLUME_FEATURES,
        ..volume(
            Level::Ultimate,
            "hfs",
            "HFS volume",
            28,
            &["hfs"],
            "Mac OS Standard volumes, the format before HFS+ that later systems still wrote: overflow extents, Mac OS Roman names, local times, and resource forks and Finder info as AppleDouble. An HFS+ volume in an HFS wrapper opens as HFS+. See [Disk images](disk-images.md).",
        )
    },
    FormatRecord {
        operations: APPLE_VOLUME_OPERATIONS,
        features: APPLE_VOLUME_FEATURES,
        codecs: APPLE_CODECS,
        ..volume(
            Level::Ultimate,
            "hfsplus",
            "HFS+ volume",
            28,
            &["hfsplus"],
            "Clean or journaled HFS+ with an empty journal, overflow extents, hard links, Apple file compression and Mac metadata as AppleDouble. Folder hard links stay visible, unfollowed. See [Disk images](disk-images.md).",
        )
    },
    FormatRecord {
        operations: APPLE_VOLUME_OPERATIONS,
        features: APPLE_VOLUME_FEATURES,
        codecs: APPLE_CODECS,
        ..volume(
            Level::Ultimate,
            "hfsx",
            "HFSX volume",
            28,
            &["hfsx"],
            "Case-sensitive HFS+, read as HFS+.",
        )
    },
    FormatRecord {
        operations: APFS_OPERATIONS,
        features: APPLE_VOLUME_FEATURES,
        codecs: APPLE_CODECS,
        ..volume(
            Level::Ultimate,
            "apfs",
            "APFS container",
            28,
            &["apfs"],
            "The newest checkpoint of an APFS container: every volume, hard links, sparse files, Apple file compression and Mac metadata as AppleDouble. Encrypted and sealed volumes are named, not read; snapshots are a separate view, and a volume marked to go back to one shows its files. No Fusion containers. See [Disk images](disk-images.md).",
        )
    },
    FormatRecord {
        operations: SNAPSHOT_OPERATIONS,
        codecs: &[package_codec("stored", "Blocks of the container.")],
        ..volume(
            Level::Ultimate,
            "apfs-snapshots",
            "APFS snapshots",
            28,
            &[],
            "Choose this view in Open As on an APFS container with snapshots. Each snapshot is an image that opens with its files of that time. See [Disk images](disk-images.md#apfs-snapshots-979).",
        )
    },
    FormatRecord {
        features: PARTITION_SET_FEATURES,
        ..partition(
            Level::Ultimate,
            "lvm",
            "LVM physical volume",
            &[],
            "Each logical volume is an entry that opens. Linear and striped volumes, mirrors, RAID of each level, thin volumes, snapshots, and volumes with a cache that writes through. The other physical volumes of the group can be partitions of the same image; a volume that needs one that is missing is marked. Mirrors and RAID 1 and 10 need one complete copy, and RAID 4, 5 and 6 all of the data. See [Disk images](disk-images.md#volume-groups-of-lvm-1143).",
        )
    },
    FormatRecord {
        codecs: &[package_codec(
            "deflate",
            "Independent zlib blocks with 4 KiB pages.",
        )],
        operations: COMPRESSED_VOLUME_OPERATIONS,
        ..volume(
            Level::Ultimate,
            "cramfs",
            "CramFS volume",
            29,
            &["cramfs"],
            "CramFS v2 in either byte order with sorted directories and standard pointers. Opening verifies the image CRC-32. No hole flags, boot padding or alternate page sizes.",
        )
    },
    FormatRecord {
        codecs: &[
            package_codec("stored", "Uncompressed blocks and logical zeros."),
            package_codec(
                "deflate",
                "SquashFS gzip compression, including shared fragments.",
            ),
            package_codec("lzma2", "XZ streams, also with a filter for programs."),
            package_codec("lzma", "The older LZMA streams."),
            package_codec("lzo", "LZO1X streams."),
            package_codec("lz4", "LZ4 blocks."),
            package_codec("zstd", "Zstandard frames."),
        ],
        operations: COMPRESSED_VOLUME_OPERATIONS,
        ..volume(
            Level::Ultimate,
            "squashfs",
            "SquashFS volume",
            29,
            &["sqfs", "squashfs"],
            "SquashFS 4.0 with each of its compressors and blocks up to 1 MiB. Info shows extended attributes and the options of the compressor. An image behind a program, as in an AppImage, is a choice under Open As. Older versions are named and not read. See [Disk images](disk-images.md#compressed-file-systems-118).",
        )
    },
    volume(
        Level::Ultimate,
        "exfat",
        "exFAT volume",
        30,
        &["exfat"],
        "exFAT 1.0 with one allocation table, valid data length and contiguous or chained files. A volume that was not unmounted cleanly opens with a warning, and an item that cannot be read is marked. See [Disk images](disk-images.md#exfat-1131).",
    ),
    FormatRecord {
        id: "ihex",
        label: "Intel HEX records",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[31],
        further_matrix_rows: &[],
        aliases: &["intel hex", "intel-hex"],
        extensions: &["hex", "ihex"],
        provider: Some(OBJECT_PROVIDER),
        operations: FIRMWARE_OPERATIONS,
        features: OBJECT_FEATURES,
        codecs: &[package_codec(
            "stored",
            "Original lines and decoded contiguous address ranges.",
        )],
        pending: &[],
        boundary: "Records 00–05 with segments, 32-bit addresses or both. A damaged record is marked and its data left out. The lines of a file over 1 MiB are not listed one by one. See [Firmware files](firmware-files.md#intel-hex).",
    },
    FormatRecord {
        id: "uefi",
        label: "UEFI firmware files",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[31],
        further_matrix_rows: &[],
        aliases: &["ffs2", "ffs3", "firmware"],
        extensions: &["fv", "ffs", "fd"],
        provider: Some(OBJECT_PROVIDER),
        operations: FIRMWARE_OPERATIONS,
        features: OBJECT_FEATURES,
        codecs: &[
            package_codec("stored", "Original file and section bytes."),
            package_codec(
                "lzma",
                "Sections in the LZMA of EDK II, also with the filter for x86 code.",
            ),
            package_codec("brotli", "Sections in the Brotli of EDK II."),
            package_codec(
                "tiano",
                "The compression of the UEFI specification and its variant with five position bits.",
            ),
        ],
        pending: &[],
        boundary: "Images with any number of volumes, single volumes with the file systems FFS2 and FFS3, and single files. The variables of EDK II are listed by name. Volumes with another file system stay as original bytes. An image that begins with other data than a volume or empty space is not recognized. See [Firmware files](firmware-files.md#uefi-volumes-and-files).",
    },
    FormatRecord {
        id: "ole-cfb",
        label: "OLE compound storage",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[32],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["cfb", "ole"],
        provider: Some(COMPOUND_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                COMPOUND_PROVIDER,
                "The compound file signature and a valid version 3 or 4 sector layout. A file extension is not required.",
            ),
            offered(
                O::List,
                S::Partial,
                COMPOUND_PROVIDER,
                "Storages and streams by directory ID, including empty and unknown streams. Allocation chains are checked without reading all payloads.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                COMPOUND_PROVIDER,
                "The original UTF-16LE name bytes, directory ID, class ID, state and recorded FILETIME values. Control characters are shown by number.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                COMPOUND_PROVIDER,
                "Mini-stream and regular sectors in allocation order. Preview and hashing read the selected bytes.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                COMPOUND_PROVIDER,
                "The original stream payloads, with the shared path and collision checks. There is no conversion to a document.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                COMPOUND_PROVIDER,
                "Readability, allocation and stream lengths only. The container has no payload checksums. Signatures are not validated.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "A document's encrypted data remains opaque.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "There is no header password.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Streams have independent extents.",
            ),
            feature(F::Volumes, S::Unsupported, &[], "A single compound file."),
            feature(F::Comments, S::Unsupported, &[], NO_COMMENTS),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Extraction keeps stream contents and hierarchy. The class, state and timestamps remain properties of the document.",
            ),
        ],
        codecs: &[CodecRecord {
            id: "stored",
            decode: S::Partial,
            encode: S::Unsupported,
            evidence: None,
            pending: &[],
            note: "Regular and mini-sector streams.",
        }],
        pending: &[],
        boundary: "Raw OLE streams, including document-specific data. See [Compound storage](compound-storage.md).",
    },
    FormatRecord {
        id: "eml",
        label: "Email message",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[33],
        further_matrix_rows: &[],
        aliases: &["mime", "rfc822", "message"],
        extensions: &["eml"],
        provider: Some(MAIL_PROVIDER),
        operations: MAIL_OPERATIONS,
        features: MAIL_FEATURES,
        codecs: MIME_CODECS,
        pending: &[],
        boundary: "RFC 5322 and MIME messages with nested multiparts and attached messages, up to 32 levels. No remote content is fetched. See [Mail](mail.md).",
    },
    FormatRecord {
        id: "mht",
        label: "MHTML web archive",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[33],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["mht", "mhtml"],
        provider: Some(MAIL_PROVIDER),
        operations: MAIL_OPERATIONS,
        features: MAIL_FEATURES,
        codecs: MIME_CODECS,
        pending: &[],
        boundary: "Pages saved as multipart/related. Parts are named by their Content-Location; links are kept as details and never followed. See [Mail](mail.md).",
    },
    FormatRecord {
        id: "mbox",
        label: "Mailbox",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[33],
        further_matrix_rows: &[],
        aliases: &["mailbox"],
        extensions: &["mbox", "mbx"],
        provider: Some(MAIL_PROVIDER),
        operations: MAIL_OPERATIONS,
        features: MAIL_FEATURES,
        codecs: MIME_CODECS,
        pending: &[],
        boundary: "mboxo and mboxrd: a message starts at a From line after a blank line, or at one with a sender, a weekday and a time. Escaped >From lines stay as stored. See [Mail](mail.md).",
    },
    FormatRecord {
        id: "pst",
        label: "Outlook PST",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[34],
        further_matrix_rows: &[],
        aliases: &["outlook", "personal folders"],
        extensions: &[],
        provider: Some(OUTLOOK_PROVIDER),
        operations: outlook_operations!(
            "The folders from the one that Outlook shows as the top, and in each message its headers, text, HTML, RTF and attachments. An attached message is a folder. Folders that Outlook hides are under Other folders if they hold messages."
        ),
        features: OUTLOOK_FEATURES,
        codecs: OUTLOOK_CODECS,
        pending: &[],
        boundary: "Files of Outlook 2003 and later. Compared with libpff on files that Outlook and other programs wrote. What a damaged part lost is named. ArcForge registers no file type. See [Outlook files](outlook.md).",
    },
    FormatRecord {
        id: "pst-ansi",
        label: "Outlook PST (ANSI)",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[34],
        further_matrix_rows: &[],
        aliases: &["outlook 97"],
        extensions: &[],
        provider: Some(OUTLOOK_PROVIDER),
        operations: outlook_operations!(
            "As in the Unicode layout. The names of folders have no recorded encoding: ArcForge takes the one that most messages name, and the user can choose another."
        ),
        features: OUTLOOK_FEATURES,
        codecs: OUTLOOK_CODECS,
        pending: &[],
        boundary: "Files of Outlook 97 to 2002. No file that Outlook wrote was found, so this layout was checked only with files that a script of this project wrote and libpff read. See [Outlook files](outlook.md).",
    },
    FormatRecord {
        id: "ost",
        label: "Outlook OST",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[34],
        further_matrix_rows: &[],
        aliases: &["offline outlook"],
        extensions: &[],
        provider: Some(OUTLOOK_PROVIDER),
        operations: outlook_operations!(
            "As in a PST file, from the top folder of the mailbox. The file holds what Outlook had copied from the server, so a message can be there without its attachments."
        ),
        features: OUTLOOK_FEATURES,
        codecs: OUTLOOK_CODECS,
        pending: &[],
        boundary: "Files of Outlook 2003 to 2010. Compared with libpff on one file that Outlook wrote. A file with the layout of Outlook 97 to 2002 is refused by name, because no sample is known. ArcForge registers no file type. See [Outlook files](outlook.md).",
    },
    FormatRecord {
        id: "ost-2013",
        label: "Outlook OST (2013)",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[34],
        further_matrix_rows: &[],
        aliases: &["ost 4k"],
        extensions: &[],
        provider: Some(OUTLOOK_PROVIDER),
        operations: outlook_operations!(
            "As in a PST file, from the top folder of the mailbox. The file holds what Outlook had copied from the server, so a message can be there without its attachments."
        ),
        features: OUTLOOK_FEATURES,
        codecs: &[
            OUTLOOK_STORED,
            package_codec(
                "zlib",
                "Packed blocks. One that does not unpack to its recorded size is refused.",
            ),
            OUTLOOK_RTF,
        ],
        pending: &[],
        boundary: "Files of Outlook 2013 and later, with pages of 4 KiB. Microsoft does not document this layout. Compared with libpff on three files that Outlook wrote. A file that Windows Information Protection encrypts is refused by name. See [Outlook files](outlook.md).",
    },
    FormatRecord {
        id: "tbb",
        label: "The Bat! message base",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[35],
        further_matrix_rows: &[],
        aliases: &["the bat", "messages.tbb"],
        extensions: &[],
        provider: Some(MAIL_PROVIDER),
        operations: MAIL_OPERATIONS,
        features: MAIL_FEATURES,
        codecs: MIME_CODECS,
        pending: &[],
        boundary: "Messages as they were received, deleted ones too, without the index of the base. Compared with TheBat::Read_TBB on a generated base and two that The Bat! wrote. An encrypted base is refused, because no description of one is public. ArcForge registers no file type. See [Mail](mail.md#message-bases-of-the-bat-1044).",
    },
    FormatRecord {
        id: "tnef",
        label: "TNEF winmail.dat",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[35],
        further_matrix_rows: &[],
        aliases: &["winmail.dat", "ms-tnef"],
        extensions: &["tnef"],
        provider: Some(MAIL_PROVIDER),
        operations: MAIL_OPERATIONS,
        features: MAIL_FEATURES,
        codecs: &[
            package_codec(
                "stored",
                "Attachments, attached Outlook messages as TNEF streams, plain text and stored RTF bodies.",
            ),
            package_codec(
                "LZFu",
                "Compressed RTF message bodies with checked lengths, end reference and CRC.",
            ),
        ],
        pending: &[],
        boundary: "Message and attachment attributes with their checksums. Read the plain text and RTF bodies separately and use attachment properties for names, types and IDs. See [Mail](mail.md).",
    },
    FormatRecord {
        id: "pdf",
        label: "PDF contents",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[36],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(OBJECT_PROVIDER),
        operations: &[
            not_offered(
                O::Detect,
                S::Unsupported,
                &[],
                "Choose pdf explicitly. A PDF opens as a document otherwise.",
            ),
            offered(
                O::List,
                S::Partial,
                OBJECT_PROVIDER,
                "Attachments from the list of attachments, page notes and associated files, scripts, XMP metadata, images, sounds and 3D models. All updates of the document count.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                OBJECT_PROVIDER,
                "Names, dates, descriptions, sizes and MD5 values of attachments, facts about images, and the addresses and outside files that the document names.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                OBJECT_PROVIDER,
                "Decode one file as it is read, with Cancel inside it.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                OBJECT_PROVIDER,
                "Attachments, metadata and models as they were added. JPEG and JPEG 2000 images are files at once. Other images and sounds are bare samples or data without a file header.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                OBJECT_PROVIDER,
                "Decode every file and compare the size and MD5 that the document gives for an attachment and the Adler-32 of Flate data.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: PDF_FEATURES,
        codecs: &[
            package_codec("stored", "Data without a filter, and image data as it is."),
            package_codec("deflate", "Flate with PNG and TIFF predictors."),
            package_codec("lzw", "LZW with both code changes and the predictors."),
            package_codec("run-length", "RunLength."),
            package_codec("ascii85", "ASCII85."),
            package_codec("ascii-hex", "ASCIIHex."),
        ],
        pending: &[],
        boundary: "Choose --open-as pdf, or Look Inside in the window. Scripts are data and never run, and no address or outside file is opened. Encryption for certificates, inline images and forms in XFA are not read. See [PDF contents](pdf.md).",
    },
    pending(
        "pdb",
        "Program database",
        37,
        &["msf"],
        &[6],
        "MSF 7.00 and 2.00 were read in a prototype; the 2.00 evidence is a converted file. A source path and its checksum are not the source file. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md).",
    ),
    pending(
        "portable-pdb",
        "Portable program database",
        37,
        &[],
        &[6],
        ".NET metadata, not MSF. Read in a prototype, alone and out of a program. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md).",
    ),
    pending(
        "msfz",
        "Compressed program database",
        37,
        &[],
        &[6],
        "MSFZ 0 is experimental by its own specification, and no file written by a Microsoft tool was found. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md).",
    ),
    pending(
        "swf",
        "Flash movie",
        38,
        &[],
        &[6],
        "Unpacking the movie is not an export of its resources. ActionScript is data and never runs. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md).",
    ),
    pending(
        "flv",
        "Flash video",
        38,
        &[],
        &[6],
        "Listing tags, saving a track and decoding it are separate. Encrypted tags have no sample. See [PDF, PDB, SWF and FLV](research/documents-debug-media.md).",
    ),
    FormatRecord {
        id: "egosoft-cat",
        label: "Egosoft X catalog",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[39],
        further_matrix_rows: &[],
        aliases: &["cat"],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The format has no signature. A file that ends in .cat is one when every line of it fits, for X2 and X3 after its mask is removed.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The files with their paths. A file whose data is not all in the data file is marked. Names have no recorded encoding, so the user can choose one.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "Sizes and places. X Rebirth and X4 have dates in UTC and MD5, too.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "Files as they are, one at a time. A packed file or an archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Copy the files through the shared placement and collision policy.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Compare each selected file of X Rebirth and X4 with its MD5. The catalogs of X2 and X3 have no checksum, and the result says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "The data of X2 and X3 is masked with a constant, which is no encryption.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The list of X2 and X3 is masked with a constant, which is no encryption.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each file is stored on its own.",
            ),
            feature(
                F::Volumes,
                S::Partial,
                &[],
                "The files are in a .dat file with the name of the catalog. It is found beside the catalog, and the user can give it when it is elsewhere.",
            ),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Dates can be restored.",
            ),
        ],
        codecs: &[package_codec(
            "stored",
            "Files as they are, for X2 and X3 after the mask is removed.",
        )],
        pending: &[],
        boundary: "The catalogs of X2, X3, X Rebirth and X4, each on its own: ArcForge does not lay several over each other as the games do. See [Game archives](game-archives.md#egosoft-x-catalogs).",
    },
    FormatRecord {
        id: "egosoft-pck",
        label: "Egosoft packed file",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[39],
        further_matrix_rows: &[],
        aliases: &["pbd", "pbb"],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The start of a gzip stream after the mask of the first byte is removed. The name does not matter.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The one file, with the name that the games look for: .xml, .txt or .dds for a .pck by its contents, .bod for a .pbd and .bob for a .pbb.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "The size, the date in UTC, CRC-32 and the mask.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "The unpacked file.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Unpack the file through the shared placement and collision policy.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Compare the file with its size and CRC-32.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "The file is masked with a byte that it starts with, which is no encryption.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The format has no encrypted header.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "A packed file holds one file.",
            ),
            feature(
                F::Volumes,
                S::Unsupported,
                &[],
                "A packed file is one file.",
            ),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "The date can be restored.",
            ),
        ],
        codecs: &[package_codec(
            "deflate",
            "The gzip stream after the mask is removed.",
        )],
        pending: &[],
        boundary: "Masked files of X2 and X3. Without a mask they are gzip files and open as such. See [Game archives](game-archives.md#egosoft-packed-files).",
    },
    FormatRecord {
        id: "freespace-vp",
        label: "FreeSpace VP",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[39],
        further_matrix_rows: &[],
        aliases: &["vp"],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The name VPVP and a version at the start of the file.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The files and folders with their dates. When a row of the list is damaged, the files before it are shown. Names have no recorded encoding, so the user can choose one.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "Sizes, places and dates in UTC.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "Files as they are, one at a time. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Copy the files through the shared placement and collision policy. A file that FreeSpace Open compressed is left out, and the report says why.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Read each selected file and compare its size. The format has no checksum, and the result says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "No encryption is known in this format.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The list is not encrypted.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each file is stored on its own.",
            ),
            feature(F::Volumes, S::Unsupported, &[], "An archive is one file."),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Dates can be restored.",
            ),
        ],
        codecs: &[package_codec("stored", "Files as they are.")],
        pending: &[],
        boundary: "Version 2. Other versions are refused by name. Files that FreeSpace Open compressed are named and not read, because no free description of that form was found. See [Game archives](game-archives.md#freespace-vp).",
    },
    FormatRecord {
        id: "homeworld-big",
        label: "Homeworld BIG",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[39],
        further_matrix_rows: &[],
        aliases: &["big"],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The name RBF1.23 at the start of the file.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The files with their paths and dates. A file whose row does not fit the archive gets a number as its name. Names have no recorded encoding, so the user can choose one.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "Sizes, places, dates in UTC and the method.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "Stored files as they are, and packed files unpacked, one at a time. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Copy or unpack the files through the shared placement and collision policy.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Read each selected file and compare its size. The format has checksums of the names and none of the data, and the result says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "Names are masked with a constant, and the data is not.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The list is not encrypted.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each file is packed on its own.",
            ),
            feature(F::Volumes, S::Unsupported, &[], "An archive is one file."),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Dates can be restored.",
            ),
        ],
        codecs: &[
            package_codec("stored", "Files as they are."),
            package_codec("lzss", "The packing of the game, with a window of 4 KiB."),
        ],
        pending: &[],
        boundary: "The archives of Homeworld and Cataclysm. The archives of Homeworld Classic have the same signature and another list, and they are refused by name. See [Game archives](game-archives.md#homeworld-big).",
    },
    FormatRecord {
        id: "relic-sga",
        label: "Relic SGA",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[39],
        further_matrix_rows: &[],
        aliases: &["sga"],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The name _ARCHIVE at the start of the file.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The files and folders. The drives of an archive are folders when it has more than one. When a part of the table is damaged, the files before it are shown.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "The title, sizes, places, dates in UTC, CRC-32 and the method.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "Stored files as they are, and zlib files unpacked, one at a time. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Copy or unpack the files through the shared placement and collision policy.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Compare each selected file with its CRC-32. A test of the whole archive compares the MD5 of the table and the data, too. A file without a CRC-32 is named as not verified.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "No encryption is known in version 2.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The table is not encrypted.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each file is packed on its own.",
            ),
            feature(F::Volumes, S::Unsupported, &[], "An archive is one file."),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "Dates can be restored.",
            ),
        ],
        codecs: &[
            package_codec("stored", "Files as they are."),
            package_codec("zlib", "Files packed with zlib."),
        ],
        pending: &[],
        boundary: "Version 2 of Homeworld 2 and Dawn of War. Later versions are refused by name. See [Game archives](game-archives.md#relic-sga).",
    },
    FormatRecord {
        id: "vpk",
        label: "Valve VPK",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[40],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The VPK signature at the start of the file with the list.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The files in their folders, also when a numbered file is missing. A list that is damaged is shown up to the damage. Names have no recorded encoding, so the user can choose one.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "Sizes, the CRC-32 and the place of each file. The version, and which checksums of version 2 are compared.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "Files from the list, from the data after it and from the numbered files, one at a time. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Copy the files through the shared placement and collision policy. A file whose numbered file is missing is left out, and the report names what is missing.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Read each selected file and compare its CRC-32. A test of the whole archive compares the MD5 of the blocks of data and of the file with the list, too.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "No encryption is known in this format.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The list is not encrypted.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each file is stored on its own.",
            ),
            feature(
                F::Volumes,
                S::Partial,
                &[],
                "The numbered files are found by the name of the file with the list, in a folder or inside another archive.",
            ),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "The format records no times or attributes, so files get the defaults of the file system.",
            ),
        ],
        codecs: &[package_codec("stored", "Files as they are.")],
        pending: &[],
        boundary: "Versions 1 and 2. Other versions are refused by name. The signature of version 2 and hashes that are not MD5 are named and not compared. See [Game archives](game-archives.md#valve-vpk).",
    },
    FormatRecord {
        id: "quake-pak",
        label: "PAK and WAD of Quake and Doom",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[40],
        further_matrix_rows: &[],
        aliases: &["wad", "wad2", "wad3", "iwad", "pwad"],
        extensions: &[],
        provider: Some(OBJECT_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                OBJECT_PROVIDER,
                "Quake PACK directories and WAD2, WAD3, IWAD or PWAD headers. A .pak filename alone is ambiguous.",
            ),
            offered(
                O::List,
                S::Partial,
                OBJECT_PROVIDER,
                "Stored PAK files and uncompressed WAD lumps with separate entry IDs.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                OBJECT_PROVIDER,
                "Directory order, byte offsets and WAD lump types.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                OBJECT_PROVIDER,
                "Preview and hash the stored member.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                OBJECT_PROVIDER,
                "Export the stored bytes. Repeated names keep separate entry IDs and share the output collision rules.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                OBJECT_PROVIDER,
                "Check structure and lengths and read the payloads. There is no per-member integrity claim.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: OBJECT_FEATURES,
        codecs: &[package_codec("stored", "Stored files and lumps.")],
        pending: &[],
        boundary: "Read-only Quake PAK and WAD2, GoldSrc WAD3 and Doom IWAD and PWAD. No compressed lumps or texture conversion. See [game engine archives](research/game-archives.md).",
    },
    FormatRecord {
        id: "bsp",
        label: "Quake and Source maps",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[40],
        further_matrix_rows: &[],
        aliases: &["vbsp"],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The name VBSP of a Source map. A Quake or GoldSrc map has only a small number there, so its whole table of lumps must fit, too.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The lumps that have data, under their numbers and what they hold. A number that means different things in different engines has no name. Lumps that newer map compilers add behind a Quake map are listed under their own names.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "Sizes and places. The version of the map and of its lumps, and the revision of a Source map.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "Lumps as they are, or unpacked when the map compiler packed them with LZMA. The ZIP inside a Source map opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Copy the lumps through the shared placement and collision policy. A lump with an unknown mark is left out, and the report says why.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Read each selected lump and compare its size. The format has no checksum, and the result says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "No encryption is known in this format.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The table is not encrypted.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each lump is stored or packed on its own.",
            ),
            feature(F::Volumes, S::Unsupported, &[], "A map is one file."),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "The format records no times or attributes, so files get the defaults of the file system.",
            ),
        ],
        codecs: &[
            package_codec("stored", "Lumps as they are."),
            package_codec("lzma", "Lumps of a compressed Source map."),
        ],
        pending: &[],
        boundary: "Versions 29 and 30 of Quake and GoldSrc, and the maps of the Source engine. The table of Left 4 Dead 2 is refused by name, and so is a lump with an unknown mark. Geometry and textures are not converted. See [Game archives](game-archives.md#maps-of-quake-goldsrc-and-source).",
    },
    pending(
        "steam-cache",
        "Steam GCF, NCF and Xbox XZP",
        40,
        &["gcf", "ncf", "xzp"],
        &[6],
        "No permissive description and no legal sample was found. See [game engine archives](research/game-archives.md).",
    ),
    FormatRecord {
        id: "mpq",
        label: "MPQ archive",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[41],
        further_matrix_rows: &[],
        aliases: &["mopaq", "sc2replay", "sc2map", "s2ma", "w3x", "w3m"],
        extensions: &[],
        provider: Some(ENGINE_PROVIDER),
        operations: engine_operations!(
            "The signature at the start of the file, or after the 512 bytes of a Warcraft III map.",
            "The files in their folders, with the names from the list in the archive. A file without a name gets a number.",
            "Sizes, the language of a file, and the version and the sector size of the archive.",
            "Decoded files. An archive among them opens from a decoded copy.",
            "Decode each file and compare the CRC-32 and MD5 of (attributes), the checksums of the sectors and the MD5 of the stored data, as far as the archive has them. A file with none is reported as not checked.",
        ),
        features: MPQ_FEATURES,
        codecs: &[
            package_codec("stored", "Files that are not compressed."),
            package_codec(
                "mpq",
                "zlib, bzip2, PKWARE, sparse, Huffman and ADPCM, alone or together, and LZMA, chosen for each sector.",
            ),
            package_codec(
                "pkware",
                "Files of old archives that have only this method.",
            ),
        ],
        pending: &[],
        boundary: "Versions 1 to 4 with the hash table and the block table or with only HET and BET, StarCraft II replays and maps, and Warcraft III maps. An encrypted file is read when its name is in the list of the archive, because the key is made from the name. Patches of World of Warcraft are refused by name. CASC is another format. ArcForge registers no file type. See [Game engine archives](game-engines.md#mpq).",
    },
    FormatRecord {
        id: "renpy",
        label: "Ren'Py archive",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[42],
        further_matrix_rows: &[],
        aliases: &["rpa", "rpi"],
        extensions: &[],
        provider: Some(ENGINE_PROVIDER),
        operations: engine_operations!(
            "The signature at the start of the file. The index of version 1.0 has none, so it needs the extension .rpi and an index that fits its data.",
            "The files in their folders, from the index.",
            "Sizes, and the version of the archive. For version 1.0, the name of the file with the data.",
            "Files as they are stored. An archive among them opens in place.",
            "Read each file and compare its length. The format has no checksum, so a file is reported as not checked.",
        ),
        features: RENPY_FEATURES,
        codecs: &[package_codec("stored", "Files as they are.")],
        pending: &[],
        boundary: "Versions 1.0, 2.0 and 3.0. The index is a Python pickle: ArcForge reads the plain data in it, refuses anything else and runs nothing. Versions that other programs made up, such as 3.2 and 4.0, are refused by name. ArcForge registers no file type. See [Game engine archives](game-engines.md#renpy).",
    },
    FormatRecord {
        id: "rpg-maker",
        label: "RPG Maker archive",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[42],
        further_matrix_rows: &[],
        aliases: &["rgssad", "rgss2a", "rgss3a"],
        extensions: &[],
        provider: Some(ENGINE_PROVIDER),
        operations: engine_operations!(
            "The signature at the start of the file.",
            "The files in their folders. Version 1 has no list, so ArcForge goes from file to file.",
            "Sizes, and the version of the archive.",
            "Files with the mask of the format taken off. An archive among them opens from a decoded copy.",
            "Read each file and compare its length. The format has no checksum, so a file is reported as not checked.",
        ),
        features: RPG_MAKER_FEATURES,
        codecs: &[package_codec(
            "stored",
            "Files under the mask of the format.",
        )],
        pending: &[],
        boundary: "Version 1 of RPG Maker XP and VX, and version 3 of VX Ace. The keys are a constant of the format or in the file. Older names can be in Shift JIS: choose the filename encoding. ArcForge registers no file type. See [Game engine archives](game-engines.md#rpg-maker).",
    },
    FormatRecord {
        id: "godot-pck",
        label: "Godot PCK",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[42],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(ENGINE_PROVIDER),
        operations: engine_operations!(
            "The signature at the start of the file. In a Windows or Linux program, the length and the signature at its end, or the section of a signed one.",
            "The files in their folders, from the list in the PCK.",
            "Sizes, the MD5 of each file, and the versions of the PCK and of Godot.",
            "Files as they are stored. An archive among them opens in place.",
            "Read each file and compare its MD5. A file without one is reported as not checked.",
        ),
        features: GODOT_FEATURES,
        codecs: &[package_codec("stored", "Files as they are.")],
        pending: &[],
        boundary: "Versions 1 to 4, alone or at the end of a program. Imported pictures and sounds keep the form that Godot uses. Encrypted files, sparse packages and the entries of a patch are named and not read. Egosoft's .pck is another format, and ArcForge registers no file type. See [Game engine archives](game-engines.md#godot-pck).",
    },
    FormatRecord {
        id: "unity",
        label: "Unity bundle",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[42],
        further_matrix_rows: &[],
        aliases: &["unity3d", "assetbundle", "unityraw", "unityweb"],
        extensions: &[],
        provider: Some(ENGINE_PROVIDER),
        operations: engine_operations!(
            "The signature at the start of the file.",
            "The files that Unity put into the bundle, in the order of their data.",
            "Sizes, the versions of the bundle and of Unity, and the compression.",
            "Unpacked files. An archive among them opens in place if the bundle is not compressed, and from an unpacked copy otherwise.",
            "Unpack each file and compare its length. The format has no checksum, so a file is reported as not checked.",
        ),
        features: UNITY_FEATURES,
        codecs: &[
            package_codec("stored", "Blocks as they are."),
            package_codec(
                "lz4",
                "Blocks of LZ4 and LZ4HC, 128 KiB each in the files of Unity.",
            ),
            package_codec("lzma", "One block for all files in the bundles of Unity."),
            package_codec(
                "zstd",
                "Blocks of Zstandard, in test files of the newest Unity.",
            ),
        ],
        pending: &[],
        boundary: "UnityFS 6 to 9, UnityRaw and UnityWeb 1 to 3, and UnityWebData 1.0. The files are Unity's own: ArcForge does not list the objects in them and does not convert pictures, sounds and models. LZHAM blocks and the encryption of Unity China are refused by name. ArcForge registers no file type. See [Game engine archives](game-engines.md#unity).",
    },
    FormatRecord {
        id: "zanzarah",
        label: "Zanzarah PAK",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[42],
        further_matrix_rows: &[],
        aliases: &["pak"],
        extensions: &[],
        provider: Some(GAME_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                GAME_PROVIDER,
                "The format has no signature. A file is one when its whole list fits it and the first file starts as the files of this format do.",
            ),
            offered(
                O::List,
                S::Partial,
                GAME_PROVIDER,
                "The files with their paths, without the step to the folder above that each path starts with. Names have no recorded encoding, so the user can choose one.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                GAME_PROVIDER,
                "Sizes and places. The format has no dates or attributes.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                GAME_PROVIDER,
                "Files as they are, one at a time. An archive among them opens in place.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                GAME_PROVIDER,
                "Copy the files through the shared placement and collision policy.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                GAME_PROVIDER,
                "Read each selected file and compare its size. The format has no checksum, and the result says so.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "No encryption is known in this format.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "The list is not encrypted.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each file is stored on its own.",
            ),
            feature(F::Volumes, S::Unsupported, &[], "An archive is one file."),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The format has no comments.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "The format has no dates or attributes.",
            ),
        ],
        codecs: &[package_codec("stored", "Files as they are.")],
        pending: &[],
        boundary: "The archives of Zanzarah: The Hidden Portal. See [Game archives](game-archives.md#zanzarah-pak).",
    },
    pending(
        "wolfrpg",
        "Wolf RPG archive",
        42,
        &["wolf"],
        &[6],
        "The key is in the game's engine, and no free sample was found. See [game engine archives](research/game-archives.md).",
    ),
    // The epic was written before this format was asked for. It is a plain
    // container, as those of this row are.
    FormatRecord {
        id: "asar",
        label: "ASAR",
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[8],
        further_matrix_rows: &[],
        aliases: &["electron"],
        extensions: &[],
        provider: Some(ASAR_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                ASAR_PROVIDER,
                "The format has no signature. A file is one when the four lengths at its start fit each other and a JSON object follows.",
            ),
            offered(
                O::List,
                S::Partial,
                ASAR_PROVIDER,
                "Files, folders and links in the order of the list. A file that lies beside the archive and is missing there says so.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                ASAR_PROVIDER,
                "Sizes, the SHA-256 of each file, which files are programs, and where the data is. The format has no dates.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                ASAR_PROVIDER,
                "Files as they are stored, in the archive or in the folder beside it. Each is compared with its size and with the SHA-256 of the whole and of its blocks.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                ASAR_PROVIDER,
                "Files, folders and links through the shared placement and collision policy. A link that leads out of the destination is left out and reported.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                ASAR_PROVIDER,
                "Read each selected file and compare its size and SHA-256. A file without one is reported as not checked.",
            ),
            not_offered(
                O::Create,
                S::Unsupported,
                &[],
                "ArcForge does not make new ASAR archives.",
            ),
            offered(
                O::Rewrite,
                S::Partial,
                ASAR_PROVIDER,
                "Deletes, renames, moves, adds and replaces files and makes folders. The data of the other files, the order of the list and fields that ArcForge does not know are kept, and new files get the SHA-256 of all of it and of its blocks. A file beside the archive is not changed. An app can compare the archive with a checksum or signature that ArcForge cannot update, so the first save warns.",
            ),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: ASAR_FEATURES,
        codecs: &[CodecRecord {
            encode: S::Partial,
            ..package_codec("stored", "Files as they are.")
        }],
        pending: &[],
        boundary: "The archives of Electron apps. ArcForge registers no file type. See [ASAR archives](asar.md).",
    },
    FormatRecord {
        id: "binhex",
        label: "BinHex",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[43],
        further_matrix_rows: &[],
        aliases: &["binhex4"],
        extensions: &["hqx", "hcx"],
        provider: Some(MAC_PROVIDER),
        operations: MAC_OPERATIONS,
        features: MAC_FEATURES,
        codecs: &[package_codec(
            "BinHex",
            "Six bits for each character and runs of one byte. The text of both forks is one stream.",
        )],
        pending: &[],
        boundary: "BinHex 4.0 in one file, with or without a message before the text. The parts of a file that was posted in several messages are not joined. See [Classic Mac files](mac-files.md).",
    },
    FormatRecord {
        id: "macbinary",
        label: "MacBinary",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[43],
        further_matrix_rows: &[],
        aliases: &["x-macbinary"],
        extensions: &["macbin"],
        provider: Some(MAC_PROVIDER),
        operations: MAC_OPERATIONS,
        features: MAC_FEATURES,
        codecs: &[package_codec("stored", "Both forks as stored.")],
        pending: &[],
        boundary: "Versions I, II and III, under any name; most are called .bin. See [Classic Mac files](mac-files.md).",
    },
    FormatRecord {
        id: "applesingle",
        label: "AppleSingle",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[43],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(MAC_PROVIDER),
        operations: MAC_OPERATIONS,
        features: MAC_FEATURES,
        codecs: &[package_codec("stored", "Both forks as stored.")],
        pending: &[],
        boundary: "Versions 1 and 2, under any name. See [Classic Mac files](mac-files.md).",
    },
    FormatRecord {
        id: "appledouble",
        label: "AppleDouble",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[43],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(MAC_PROVIDER),
        operations: MAC_OPERATIONS,
        features: MAC_FEATURES,
        codecs: &[package_codec("stored", "The metadata as stored.")],
        pending: &[],
        boundary: "A `._name` file opened on its own. It holds no data fork, so only the metadata is listed. Inside an archive such an item is [macOS metadata](apple-double.md). See [Classic Mac files](mac-files.md).",
    },
    FormatRecord {
        id: "stuffit",
        label: "StuffIt archive",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[43],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &["sit"],
        provider: Some(STUFFIT_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                STUFFIT_PROVIDER,
                "Both signatures of StuffIt 1.5 to 4.5, or the text at the start of StuffIt 5 to 7. A self-extracting `.sea` file starts with them too. A program for Windows is not searched.",
            ),
            offered(
                O::List,
                S::Partial,
                STUFFIT_PROVIDER,
                "Files and folders, and a ._name item for a resource fork or Finder information. Where a header is damaged, the items before it are listed with a warning.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                STUFFIT_PROVIDER,
                "Type, creator, Finder flags, dates, the method and CRC-16 of the data fork, and the comment of a file in StuffIt 5.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                STUFFIT_PROVIDER,
                "Read each fork on its own. A fork that is encrypted or in another method is named with the reason, and the others stay readable.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                STUFFIT_PROVIDER,
                "Write the data forks. The resource forks and the Finder information follow the choice for macOS metadata.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                STUFFIT_PROVIDER,
                "Read both forks of every file and check their CRC-16, or the CRC-32 that Arsenic has in its data.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: &[
            feature(
                F::ContentEncryption,
                S::Unsupported,
                &[],
                "Encrypted forks are listed and named as encrypted. ArcForge does not take a password for them.",
            ),
            feature(
                F::HeaderEncryption,
                S::Unsupported,
                &[],
                "StuffIt does not encrypt its headers.",
            ),
            feature(
                F::SolidStreams,
                S::Unsupported,
                &[],
                "Each fork is compressed on its own.",
            ),
            feature(
                F::Volumes,
                S::Unsupported,
                &[],
                "The segments of StuffIt are not joined.",
            ),
            feature(
                F::Comments,
                S::Unsupported,
                &[],
                "The comment of a file is shown in the inspector. It cannot be edited. Where an archive comment would be is not known.",
            ),
            feature(
                F::MetadataPreservation,
                S::Partial,
                &[],
                "On macOS, extraction gives a file its resource fork and Finder information. Elsewhere they can be kept as a ._name file. Modification times can be restored, and those without a time zone are taken for the local time of this computer.",
            ),
        ],
        codecs: &[
            package_codec("stored", "Method 0."),
            package_codec(
                "RLE90",
                "Method 1. Not checked with a file that StuffIt wrote.",
            ),
            package_codec(
                "LZW",
                "Method 2. Not checked with a file that StuffIt wrote.",
            ),
            package_codec(
                "Huffman",
                "Method 3. Not checked with a file that StuffIt wrote.",
            ),
            package_codec("LZ+Huffman", "Method 13."),
            package_codec(
                "Deflate",
                "Method 14. Not checked with a file that StuffIt wrote.",
            ),
            package_codec("Arsenic", "Method 15, in blocks of up to 16 MiB."),
        ],
        pending: &[],
        boundary: "StuffIt 1.5 to 4.5 and StuffIt 5 to 7, on their own, in an envelope such as BinHex, or in another archive. Methods 5, 6 and 8, passwords, segments and self-extracting programs for Windows are not read. See [StuffIt archives](stuffit.md).",
    },
    pending(
        "stuffit-x",
        "StuffIt X",
        43,
        &["sitx"],
        &[6],
        "No open program that was tried reads the archives made on a Mac. See [old archives and classic Mac files](research/legacy-archives.md).",
    ),
    FormatRecord {
        id: "ace",
        label: "ACE",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[44],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(ACE_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                ACE_PROVIDER,
                "A main header with its signature and a CRC that is right, at the start of the file or after the program of a self-extracting archive.",
            ),
            offered(
                O::List,
                S::Partial,
                ACE_PROVIDER,
                "Files and folders from their headers, each compared with its CRC. Names have no recorded encoding, so the user can choose one. A list that ends at damage says so.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                ACE_PROVIDER,
                "Sizes, methods, CRC-32, times, DOS attributes, the host system, the version of ACE, the volumes and the comments. Windows access rights and recovery records are named and not used.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                ACE_PROVIDER,
                "Files of ACE 1 and 2, each compared with its size and CRC-32. The dictionary is at most 4 MiB. A file of a solid archive decodes the ones before it.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                ACE_PROVIDER,
                "Files and folders through the shared placement and collision policy. A name with a drive, a leading separator or `..` is refused.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                ACE_PROVIDER,
                "Read each selected file and compare its size and CRC-32. An archive cut off or damaged after its last listed file is reported as damaged.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(
                O::Repair,
                S::Unsupported,
                &[],
                "Recovery records are named and not used.",
            ),
        ],
        features: ACE_FEATURES,
        codecs: &[
            package_codec("stored", "Method 0."),
            package_codec("ace1", "Method 1, matches with Huffman codes."),
            package_codec(
                "ace2",
                "Method 2, which adds blocks for differences, programs, sound and pictures.",
            ),
        ],
        pending: &[],
        boundary: "Archives of ACE 1 and 2 in one file, in volumes or after a program. ArcForge does not register .ace with the system, as a train simulator uses it for pictures. See [ACE archives](ace.md).",
    },
    FormatRecord {
        id: "arc",
        label: "ARC",
        level: Level::Pro,
        matrix_row: MATRIX_ROWS[44],
        further_matrix_rows: &[],
        aliases: &[],
        extensions: &[],
        provider: Some(ARC_PROVIDER),
        operations: &[
            offered(
                O::Detect,
                S::Partial,
                ARC_PROVIDER,
                "A header at the start of the file, and the start of another one, or the end of the file, where its data ends. In a file named .arc, .ark or .pak the first header is enough. The archive can be after the program of a self-extracting one. FreeArc uses .arc as well and is not taken for ARC.",
            ),
            offered(
                O::List,
                S::Partial,
                ARC_PROVIDER,
                "Files from their headers, which have no checksum. Names have no recorded encoding, so the user can choose one. The folders of PAK and of ARC 6 are read. A list that ends at damage says so.",
            ),
            offered(
                O::Metadata,
                S::Partial,
                ARC_PROVIDER,
                "Sizes, methods, CRC-16, times and the comments of PKPAK and PAK. The records that ARC 6 and later add are counted and not read.",
            ),
            offered(
                O::ReadStream,
                S::Partial,
                ARC_PROVIDER,
                "Methods 1 to 9, one file at a time, each compared with its size and CRC-16. Methods 10 and 11 of PAK are named and not read.",
            ),
            offered(
                O::RawExtract,
                S::Partial,
                ARC_PROVIDER,
                "Files and folders through the shared placement and collision policy. A file that is not read is left out and reported.",
            ),
            not_offered(O::TransformedExport, S::Unsupported, &[], NO_TRANSFORM),
            offered(
                O::Test,
                S::Partial,
                ARC_PROVIDER,
                "Read each selected file and compare its size and CRC-16. An archive cut off or damaged after its last listed file is reported as damaged.",
            ),
            not_offered(O::Create, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Rewrite, S::Unsupported, &[], ARCHIVE_REWRITE),
            not_offered(O::Repair, S::Unsupported, &[], REPAIR),
        ],
        features: ARC_FEATURES,
        codecs: &[
            package_codec("stored", "Methods 1 and 2."),
            package_codec("packed", "Method 3, runs of one byte."),
            package_codec("squeezed", "Method 4, runs and Huffman codes."),
            package_codec(
                "crunched",
                "Methods 5 to 8, LZW; all but method 5 with runs. Methods 5, 6 and 7 were checked with archives that ArcForge's own script made and arc 5.21 read.",
            ),
            package_codec("squashed", "Method 9, LZW with codes of up to 13 bits."),
        ],
        pending: &[],
        boundary: "Archives of ARC, PKARC, PKPAK and PAK. Not FreeArc, and not the variants Spark and ArcMac. Methods 10 and 11 are named and not read. ArcForge does not register .arc with the system, as other programs use it too. See [ARC archives](arc.md).",
    },
    pending(
        "ha",
        "HA",
        44,
        &[],
        &[6],
        "Needs a reader written from a description, because the original is GPL. See [old archives and classic Mac files](research/legacy-archives.md).",
    ),
    pending(
        "legacy-archives",
        "IMP, AIN, UC2, RK, LIMIT and old JAR",
        45,
        &["imp", "ain", "uc2", "rk", "lim", "j"],
        &[6],
        "The known decoders have terms or origins that ArcForge cannot take, or none was found. An old .j archive is not a Java JAR. See [old archives and classic Mac files](research/legacy-archives.md).",
    ),
    pending(
        "helper-formats",
        "Plugin formats and WCX compatibility",
        46,
        &["wcx", "observer"],
        &[114],
        "A portable protocol is distinct from the Windows plugin ABI; host isolation is required.",
    ),
];

const RAR_DECODES: &str = "Decoded by rars within the extraction output, read and time limits; checked against the entry's CRC32 or BLAKE2sp.";

const RAR_CODECS: &[CodecRecord] = &[
    CodecRecord {
        id: "stored",
        decode: S::Partial,
        encode: S::Partial,
        evidence: None,
        pending: &[],
        note: RAR_DECODES,
    },
    CodecRecord {
        id: "rar13",
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note: "RAR 1.3 and 1.4 compression; no current RAR writes it.",
    },
    CodecRecord {
        id: "rar15",
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note: "RAR 1.5 compression; no current RAR writes it.",
    },
    CodecRecord {
        id: "rar20",
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note: "RAR 2.0 compression, with audio and multimedia filters; no current RAR writes it.",
    },
    CodecRecord {
        id: "rar29",
        decode: S::Partial,
        encode: S::Partial,
        evidence: None,
        pending: &[],
        note: "RAR 2.9 to 4 compression: LZ with RarVM filters, and PPMd. New RAR 4 archives use it.",
    },
    CodecRecord {
        id: "rar5",
        decode: S::Partial,
        encode: S::Partial,
        evidence: None,
        pending: &[403],
        note: "RAR 5 compression with its x86, ARM and delta filters. New RAR 5 archives use it, with levels tuned to RAR's sizes and times: on the benchmark set levels 3 to 5 take within 1.2 times RAR's time, but at level 3 source code and executables pack about 8% larger than RAR, executables in 1.3 to 1.6 times its time, and on source code levels 4 and 5 take 2.5 to 3 times its CPU time (#403).",
    },
    CodecRecord {
        id: "rar7",
        decode: S::Partial,
        encode: S::Unsupported,
        evidence: None,
        pending: &[],
        note: "RAR 7 compression, which official RAR writes only for dictionaries over 4 GiB. Dictionaries up to RAR 7's 64 GiB are read; a file takes the memory its window can hold, at most its dictionary, and a window over 4 GiB is read only once the user allows it, as RAR and UnRAR read one only with -md (#583). A larger dictionary is refused for its entry. Not written: for a 4224 MiB dictionary rars needs 72 GiB of working memory, RAR 10 GiB (#405).",
    },
];

const fn pending(
    id: &'static str,
    label: &'static str,
    row: usize,
    aliases: &'static [&'static str],
    issues: &'static [u32],
    boundary: &'static str,
) -> FormatRecord {
    FormatRecord {
        id,
        label,
        // Said when it is read.
        level: Level::Ultimate,
        matrix_row: MATRIX_ROWS[row],
        further_matrix_rows: &[],
        aliases,
        extensions: &[],
        provider: None,
        operations: &[],
        features: &[],
        codecs: &[],
        pending: issues,
        boundary,
    }
}

const READ_ONLY_LZMA: OperationRecord = not_offered(
    O::Create,
    S::Unsupported,
    &[],
    "Read only: .lzma has no check value, and XZ, which ArcForge writes, replaces it.",
);
const READ_ONLY_RAW: OperationRecord = not_offered(
    O::Create,
    S::Unsupported,
    &[],
    "Read only. Use gzip or XZ to write a stream with a header and a check value.",
);
const READ_ONLY_LZ4: OperationRecord = not_offered(
    O::Create,
    S::Unsupported,
    &[],
    "Read only: writing LZ4 is not implemented. Zstandard, which ArcForge writes, makes smaller files.",
);
const READ_ONLY_LZOP: OperationRecord = not_offered(
    O::Create,
    S::Unsupported,
    &[],
    "Read only: writing lzop files is not implemented. Zstandard, which ArcForge writes, makes smaller files.",
);
const READ_ONLY_SZDD: OperationRecord = not_offered(
    O::Create,
    S::Unsupported,
    &[],
    "Read only: a format of old Windows setups, with no check value.",
);
const READ_ONLY_COMPRESS: OperationRecord = not_offered(
    O::Create,
    S::Unsupported,
    &[],
    "Read only: .Z has no size or check value; gzip and XZ replace it.",
);

const fn writes(note: &'static str) -> OperationRecord {
    offered(O::Create, S::Partial, STREAM_PROVIDER, note)
}

/// Extensions by format that ArcForge does not register with the system:
/// Finder, File Explorer and Linux file managers do not offer it for them. Its
/// own Files list shows such files, and what they hold decides whether they
/// open. Other programs own most of those of comics, of games and of mail
/// programs. An `.asar` file is a part of an installed app that a change can
/// stop, so a double-click should not open an editor for it. An OBB file of an
/// Android game can hold anything, so `.obb` is not here.
pub(super) const SHARED_EXTENSIONS: &[SharedExtensions] = &[
    owned("zip", ZIP_PACKAGES),
    owned("rar", &["cbr"]),
    owned("7z", &["cb7"]),
    owned("tar-ustar", &["cbt"]),
    not_owned("lzop", &["lzo", "tzo"]),
    not_owned("arc", &["arc", "ark"]),
    not_owned("ace", &["ace"]),
    not_owned("stuffit", &["sea"]),
    not_owned("vpk", &["vpk"]),
    owned("bsp", &["bsp"]),
    owned("freespace-vp", &["vp"]),
    owned("relic-sga", &["sga"]),
    owned("quake-pak", &["wad"]),
    not_owned("mpq", &["mpq"]),
    owned("mpq", &["w3x", "w3m", "sc2map", "sc2replay"]),
    not_owned("renpy", &["rpa"]),
    not_owned("rpg-maker", &["rgssad", "rgss2a", "rgss3a"]),
    owned("godot-pck", &["pck"]),
    owned("unity", &["unity3d", "assetbundle"]),
    not_owned("asar", &["asar"]),
    owned("pst", &["pst"]),
    owned("ost", &["ost"]),
    owned("tbb", &["tbb"]),
];

/// Names of archives that no other program normally opens.
const fn not_owned(format: &'static str, extensions: &'static [&'static str]) -> SharedExtensions {
    SharedExtensions {
        format,
        extensions,
        owned: false,
    }
}

/// The native preview host adapters of epic #13. What has been checked of
/// them, and on which systems, is in docs/verification/native-previews.md.
pub const PREVIEW_HOSTS: &[PreviewHostRecord] = &[
    PreviewHostRecord {
        id: "quicklook",
        label: "Quick Look extension",
        host: "Quick Look (Finder, macOS)",
        targets: &["x86_64-apple-darwin", "aarch64-apple-darwin"],
        source: PreviewHostSource::Path,
        status: S::Partial,
        formats: &[
            "zip",
            "7z",
            "tar-ustar",
            "gzip",
            "zlib",
            "bzip2",
            "xz",
            "lzma-alone",
            "zstd",
            "brotli",
            "lzip",
            "lz4",
            "compress",
            "rar",
            "cpio",
            "xar",
            "deb",
            "rpm",
            "pkg",
            "cab",
            "wim",
            "lha",
            "arj",
            "chm",
            "binhex",
            "stuffit",
        ],
        evidence: None,
        pending: &[],
        boundary: "Read only, in the extension's sandbox: the previewed file alone is readable, so the other volumes of a multi-volume archive are not.",
    },
    PreviewHostRecord {
        id: "explorer-preview",
        label: "Explorer preview handler",
        host: "Preview pane (File Explorer, Windows)",
        targets: &["x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc"],
        source: PreviewHostSource::Stream,
        status: S::Partial,
        formats: &[
            "zip",
            "7z",
            "tar-ustar",
            "gzip",
            "zlib",
            "bzip2",
            "xz",
            "lzma-alone",
            "zstd",
            "brotli",
            "lzip",
            "lz4",
            "compress",
            "rar",
            "ar",
            "cpio",
            "aar",
            "xar",
            "deb",
            "rpm",
            "pkg",
            "cab",
            "wim",
            "lha",
            "arj",
            "chm",
            "msi",
            "iso9660",
            "cue",
            "nrg",
            "mds",
            "isz",
            "raw-disk",
            "vdi",
            "vhd",
            "vhdx",
            "vmdk",
            "qcow",
            "qcow2",
            "dmg",
            "fat",
            "ntfs",
            "ext2",
            "ext3",
            "ext4",
            "hfs",
            "hfsplus",
            "hfsx",
            "apfs",
            "cramfs",
            "squashfs",
            "exfat",
            "ihex",
            "uefi",
            "ole-cfb",
            "eml",
            "mht",
            "mbox",
            "tnef",
            "binhex",
            "macbinary",
            "stuffit",
        ],
        evidence: None,
        pending: &[],
        boundary: "Read only, at low integrity: ZIP is read in place; other formats are copied privately up to 256 MiB, and a larger stream shows the limit.",
    },
];
