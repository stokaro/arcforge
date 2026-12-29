//! Why a file could not be opened (#150), found from its content rather
//! than its extension, in words a user can act on.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde::Serialize;

use super::memory::{memory_label, memory_labels};
use super::{ArchiveError, Interpretation, MemoryLimit, PasswordEvidence, UnsupportedLayout};
use crate::{BuildVariant, EditionFeature};

/// Bytes read from the start of the file to recognize its kind. An ISO 9660
/// image has its signature at 32 KiB, and Btrfs at 64 KiB.
const HEAD: usize = super::unread_images::HEAD;
/// The end record of a ZIP is in its last 64 KiB and 22 bytes.
const TAIL: u64 = 22 + u16::MAX as u64;
/// What ArcForge opens, for a file it does not: a family for every format
/// record that offers to list.
const OPENED: &str = if EVERY_FORMAT {
    "This version of ArcForge opens ZIP, 7z, RAR, TAR, AR, CPIO, Apple Archive, XAR and CAB archives, LHA and LZH archives, StuffIt archives, ARJ, ARC and ACE archives, CHM help files, InstallShield cabinets, InstallShield 3 archives, OLE compound files, MSI and MSM databases, NSIS, Inno Setup, InstallShield, install4j, Wise and CreateInstall installers, PE resources, object files, Intel HEX records, UEFI firmware files, PAK and WAD files of Quake and Doom, Valve VPK, FreeSpace VP, Homeworld BIG, Relic SGA and Zanzarah PAK archives, Egosoft X catalogs and packed files, maps of Quake and Source games, MPQ archives, Unity bundles, Godot PCK files, Ren'Py archives, RPG Maker archives, ASAR archives of Electron apps, files inside PDF documents, disk images, Windows images (WIM and ESD), saved mail and mailboxes, Outlook PST and OST files, classic Mac files (BinHex, MacBinary and AppleSingle), DEB, RPM and macOS installer packages, and single compressed files."
} else {
    "ArcForge Unpacker opens ZIP archives and TAR archives compressed with gzip (.tar.gz and .tgz)."
};
const EVERY_FORMAT: bool = BuildVariant::CURRENT.has(EditionFeature::EveryFormat);

// Unpacker does not link the other archive readers or their support records.
// Only offer known formats. The Mac tests in the full build check the minimum
// level and the actual reader of every entry against the support records.
#[cfg(any(arcforge_variant = "unpacker-free", all(test, target_os = "macos")))]
const UNPACKER_REFERRALS: &[(crate::Level, &[&str])] = &[
    (crate::Level::Free, &["tar"]),
    (
        crate::Level::Pro,
        &[
            "7-Zip",
            "RAR",
            "gzip",
            "bzip2",
            "xz",
            "Zstandard",
            "Microsoft Cabinet",
            "Windows Imaging",
            "XAR",
            "ar",
            "Apple Archive",
            "CPIO",
            "ARJ",
            "CHM",
            "lzip",
            "LZ4",
            "lzop",
            "SZDD",
            "RPM",
            "ISO disk image",
            "ACE",
            "LHA",
        ],
    ),
    (
        crate::Level::Ultimate,
        &[
            "OLE compound file",
            "InstallShield Cabinet",
            "InstallShield 3",
            "Godot PCK",
            "Ren'Py RPA",
            "RPG Maker",
            "MPQ",
            "Unity",
            "Valve VPK",
            "Source map",
            "FreeSpace VP",
            "Homeworld BIG",
            "Relic SGA",
            "Outlook",
            "ASAR",
        ],
    ),
];

#[cfg(any(arcforge_variant = "unpacker-free", all(test, target_os = "macos")))]
fn unpacker_referral(format: &str) -> Option<&'static str> {
    let (level, _) = UNPACKER_REFERRALS
        .iter()
        .find(|(_, names)| names.contains(&format))?;
    Some(match level {
        crate::Level::Free => "The Free level of ArcForge opens TAR archives.",
        // The reduced build sees the XZ signature but cannot inspect its contents.
        crate::Level::Pro if format == "xz" => {
            "The Free level of ArcForge opens TAR.XZ archives. ArcForge Pro and Ultimate also open standalone XZ streams."
        }
        crate::Level::Pro => "ArcForge Pro and Ultimate open this format.",
        crate::Level::Ultimate => "ArcForge Ultimate opens this format.",
    })
}

/// The format of a PDF that was opened as the list of its files.
const PDF_DOCUMENT: &str = "PDF document";

/// What kept a file from opening.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenFailure {
    /// The file has no bytes.
    Empty,
    /// The content is not an archive. `content` names what it is when
    /// ArcForge recognizes it, such as "a PDF document".
    NotArchive { content: Option<&'static str> },
    /// A ZIP without its end record: the end of the file is missing, which
    /// usually means an incomplete download or copy.
    Incomplete,
    /// An archive format this build does not read.
    UnsupportedFormat { format: &'static str },
    /// ArcForge reads this kind of file with a higher level of the app than the user
    /// has (#1161). Not a fault of the file.
    NeedsLevel { label: String, level: crate::Level },
    /// A file of a layout ArcForge recognizes and does not read, such as
    /// a split ZIP, refused rather than read as another layout (#84).
    UnsupportedLayout { layout: UnsupportedLayout },
    /// A ZIP whose directory is damaged; the first problem found.
    Damaged { problem: String },
    /// An archive in another format ArcForge opens whose headers cannot be
    /// read; the first problem found.
    BrokenArchive {
        format: &'static str,
        problem: String,
    },
    /// The archive's headers are encrypted and no password was given.
    PasswordRequired { format: Option<&'static str> },
    /// The file could not be read at all.
    Unreadable { reason: String },
    /// The file changed while it was read, more than its status alone, or
    /// on every reading: another application may still be writing it.
    /// Not a fault of the file.
    Changed,
    /// A provider for the format exists but is not available here, such
    /// as one whose codec failed its self-check. Not a fault of the file.
    ProviderUnavailable { provider: String, reason: String },
    /// The provider rejected the given password: its check value did, or
    /// the decrypted headers failed their checksum, which a damaged
    /// archive would also cause.
    WrongPassword { evidence: PasswordEvidence },
    /// The file can be read in more than one way and none is the default,
    /// such as an image with a ZIP appended (#53). Open As chooses one.
    InterpretationRequired {
        interpretations: Vec<Interpretation>,
        /// What the file's start shows, such as "a PNG image", when the
        /// archive is inside other content. The application for that
        /// content can open the file as what it starts as.
        content: Option<&'static str>,
    },
    /// A file the archive needs beside it, such as its next volume, is
    /// missing from the folders it may come from.
    MissingSidecar {
        #[serde(rename = "sidecar_kind")]
        kind: String,
        reference: String,
        searched: Vec<String>,
        /// The name as the file system has it; see
        /// [`ArchiveError::MissingSidecar`]. JSON gives its bytes as
        /// `native_reference`, `{encoding, hex}`.
        #[serde(
            rename = "native_reference",
            serialize_with = "super::inventory::native_name"
        )]
        native: std::ffi::OsString,
    },
    /// A file the archive refers to was refused: a path outside its folder,
    /// a device, a link or a cycle. `selectable` says whether choosing the
    /// file would do.
    SidecarDenied {
        #[serde(rename = "sidecar_kind")]
        kind: String,
        reference: String,
        reason: String,
        selectable: bool,
        /// See [`OpenFailure::MissingSidecar`].
        #[serde(
            rename = "native_reference",
            serialize_with = "super::inventory::native_name"
        )]
        native: std::ffi::OsString,
    },
    /// Reading the file needs more memory for a decoder, `needed` bytes,
    /// than `limit` gives: the memory available now, or the bound set.
    /// Nothing was decoded; the open can go on once the user allows it.
    MemoryNeeded { needed: u64, limit: MemoryLimit },
    /// Anything else, such as a limit, with the reason as given.
    Other { reason: String },
}

/// A failure with the technical reason kept for bug reports.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct OpenDiagnosis {
    #[serde(flatten)]
    pub failure: OpenFailure,
    /// The provider's own message.
    pub technical: String,
    /// What the names of the files beside it say, as a sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl OpenDiagnosis {
    /// What the failure means and what can be done, with the hint.
    pub fn explanation(&self) -> String {
        let hint = self.hint.iter().map(String::as_str);
        let text = self.failure.explanation();
        std::iter::once(&*text)
            .chain(hint)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl OpenFailure {
    /// A frame supplies a dictionary ID, never a path that ArcForge can
    /// look up beside the archive. Only the selected file can satisfy it.
    pub fn requested_dictionary(&self) -> Option<&str> {
        match self {
            Self::SidecarDenied {
                kind,
                reference,
                selectable: true,
                native,
                ..
            } if kind == super::source::SidecarKind::DICTIONARY && !native.is_empty() => {
                Some(reference)
            }
            _ => None,
        }
    }

    /// The alert's question or the CLI's first line, for the file `name`.
    pub fn summary(&self, name: &str) -> String {
        match self {
            Self::Empty => format!("“{name}” is empty."),
            Self::NotArchive { .. } if self.contents_format().is_some() => {
                format!("“{name}” is not an archive, but ArcForge can look inside.")
            }
            Self::NotArchive {
                content: Some(content),
            } => {
                format!("“{name}” is {content}, not an archive.")
            }
            Self::NotArchive { content: None } => format!("“{name}” is not an archive."),
            Self::Incomplete => format!("“{name}” is incomplete."),
            Self::UnsupportedFormat { format: "gzip" } => {
                format!("“{name}” is compressed with gzip and holds no TAR archive.")
            }
            Self::UnsupportedFormat { format } if !EVERY_FORMAT => {
                format!(
                    "“{name}” is in the {format} format, which ArcForge Unpacker does not open."
                )
            }
            Self::UnsupportedFormat { format } => {
                // "an F2FS file system", "a StuffIt X archive".
                let vowel = format.starts_with(['A', 'E', 'I', 'O', 'a', 'e', 'i', 'o']);
                let spelled = format.starts_with("F2FS");
                let article = if vowel || spelled { "an" } else { "a" };
                let thing = if super::unread_images::is_kind(format) {
                    ""
                } else {
                    " archive"
                };
                format!("“{name}” is {article} {format}{thing}, which ArcForge cannot open yet.")
            }
            Self::NeedsLevel { level, .. } => {
                format!("“{name}” opens with {}.", level.product())
            }
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::SplitZip,
            } => {
                format!(
                    "“{name}” is part of a split ZIP archive, which ArcForge opens only from its own files in a folder."
                )
            }
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::RarRecoveryVolume,
            } => format!("“{name}” is a RAR recovery volume, not an archive."),
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::EnclosedRarVolume,
            } => format!("“{name}” holds one volume of a RAR volume set."),
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::EncryptedZip,
            } => format!("“{name}” is encrypted."),
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::InstallShieldVolume,
            } => format!("“{name}” is one volume of an InstallShield 3 archive in several files."),
            Self::Damaged { .. } | Self::BrokenArchive { .. } => {
                format!("“{name}” is damaged.")
            }
            Self::PasswordRequired { .. } => format!("“{name}” is encrypted."),
            Self::Unreadable { .. } => format!("“{name}” could not be read."),
            Self::Changed => format!("“{name}” changed while ArcForge was reading it."),
            Self::ProviderUnavailable { .. } => {
                format!("“{name}” needs a component that is not available on this computer.")
            }
            Self::WrongPassword {
                evidence: PasswordEvidence::CheckValue,
            } => format!("The password for “{name}” is not correct."),
            Self::WrongPassword {
                evidence: PasswordEvidence::Checksum,
            } => format!("“{name}” could not be decrypted with this password."),
            Self::InterpretationRequired {
                interpretations, ..
            } if interpretations.len() == 1 => {
                format!("“{name}” has an archive inside it.")
            }
            Self::InterpretationRequired { .. } => {
                format!("“{name}” can be opened in more than one way.")
            }
            Self::MissingSidecar { kind, .. } => {
                format!("“{name}” needs its {kind}, which is missing.")
            }
            Self::SidecarDenied { kind, .. } => {
                format!("“{name}” refers to a {kind} that ArcForge did not open.")
            }
            Self::MemoryNeeded { needed, .. } => format!(
                "“{name}” needs {} of memory to open.",
                memory_label(*needed)
            ),
            Self::Other { .. } => format!("“{name}” could not be opened."),
        }
    }

    /// Whether ArcForge opens this file and this edition, ArcForge Unpacker,
    /// does not. The alert then points to ArcForge (#1163).
    pub fn opens_in_arcforge(&self) -> bool {
        #[cfg(arcforge_variant = "unpacker-free")]
        if let Self::UnsupportedFormat { format } = self {
            return unpacker_referral(format).is_some();
        }
        !EVERY_FORMAT
            && matches!(
                self,
                Self::UnsupportedLayout {
                    layout: UnsupportedLayout::EncryptedZip
                }
            )
    }

    /// What it means and what can be done, below the summary.
    pub fn explanation(&self) -> String {
        match self {
            Self::Empty => "The file has no content. It may not have finished downloading or copying.".into(),
            Self::NotArchive {
                content: Some(content),
            } if self.contents_format().is_some() => format!(
                "This is {content}. It can have files in it, such as attachments, images and scripts, and ArcForge can list and extract them. To read its pages, open it in the application for this kind of file."
            ),
            Self::NotArchive { content: Some(_) } if self.type_example().is_some() => {
                "Open it in the application for this kind of file instead.".into()
            }
            Self::NotArchive { content: Some(_) } => {
                "This file is not an archive that ArcForge opens.".into()
            }
            Self::NotArchive { content: None } => {
                "ArcForge found no archive format it knows in this file.".into()
            }
            Self::Incomplete => "The end of this ZIP archive is missing, which usually means its download or copy did not finish. Download or copy it again, or scan it for the entries that are there.".into(),
            Self::UnsupportedFormat { format } => {
                #[cfg(arcforge_variant = "unpacker-free")]
                if let Some(offer) = unpacker_referral(format) {
                    return format!("{OPENED} {offer} The file was not changed.");
                }
                match planned_issues(format) {
                    Some(issues) => format!(
                        "{OPENED} Support for this format is planned ({issues}); another application may open it now."
                    ),
                    None => format!("{OPENED} Another application may open this one."),
                }
            },
            Self::NeedsLevel { label, .. } => {
                format!("The format of this file is {label}. The file was not changed.")
            }
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::SplitZip,
            } => "A split ZIP keeps one archive in several files, name.z01, name.z02 and so on, with name.zip last. ArcForge opens the set from any of its files when they keep those names in one folder, where it finds the others. It does not open one of the files alone, the files joined end to end, or a set inside another archive, as a ZIP: each would list the wrong entries. Put the files in one folder with their names as the set gives them, or extract them from the archive that holds them, and open any of them there. The file was not changed.".into(),
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::RarRecoveryVolume,
            } => "RAR uses a recovery volume to rebuild a missing or damaged volume of its set; it holds no files of its own. Open the set from one of its volumes, or rebuild its missing or damaged volumes from its recovery volumes. The file was not changed.".into(),
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::EnclosedRarVolume,
            } => "ArcForge opens a volume set only from its own files in a folder, where it finds the other volumes. Extract the volumes into one folder and open the first one there. Nothing was changed.".into(),
            #[cfg(arcforge_variant = "unpacker-free")]
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::EncryptedZip,
            } => "ArcForge Unpacker opens archives without a password only. The Free level of ArcForge can ask for the password and open encrypted ZIP archives. The file was not changed.".into(),
            #[cfg(not(arcforge_variant = "unpacker-free"))]
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::EncryptedZip,
            } => "ArcForge Unpacker opens archives without a password only. ArcForge, the full application, asks for the password and opens this file. The file was not changed.".into(),
            Self::UnsupportedLayout {
                layout: UnsupportedLayout::InstallShieldVolume,
            } => "The volumes were written for one disk each and hold one archive together, and a file can start in one and go on in the next. ArcForge does not join them yet, and does not list one alone as if it were the whole archive. The file was not changed.".into(),
            Self::ProviderUnavailable { reason, .. } => format!(
                "{} The file itself was not judged.",
                sentence(reason)
            ),
            Self::WrongPassword {
                evidence: PasswordEvidence::CheckValue,
            } => "Enter the password again. The archive was not changed.".into(),
            Self::WrongPassword {
                evidence: PasswordEvidence::Checksum,
            } => "The password is wrong, or the archive is damaged: this format cannot tell the two apart. Enter the password again. The archive was not changed.".into(),
            Self::PasswordRequired { .. } => "Even its list of entries is encrypted, so it opens only with its password.".into(),
            Self::BrokenArchive { format, problem } if *format == PDF_DOCUMENT => {
                format!("The files in this PDF cannot be listed: {problem}. The file was not changed.")
            }
            Self::BrokenArchive { format, problem } => format!(
                "This {format} archive cannot be read: {problem}. The file was not changed."
            ),
            Self::Damaged { problem } => format!(
                "Its list of entries cannot be used: {problem}. Entries may still be recovered by scanning the file."
            ),
            Self::Unreadable { reason } => sentence(reason),
            Self::Changed => "Another application may still be writing it, as a download or a copy does. Open it again when it has finished changing.".into(),
            Self::InterpretationRequired {
                interpretations, ..
            } => format!(
                "It can be read as the {}. ArcForge does not choose, because the file does not start with an archive it would open by default. Open it as the one you expect.",
                interpretations
                    .iter()
                    .map(Interpretation::description)
                    .collect::<Vec<_>>()
                    .join(", or as the ")
            ),
            Self::MissingSidecar {
                reference,
                searched,
                ..
            } => {
                let place = match searched.as_slice() {
                    [] => "any folder ArcForge may read".to_owned(),
                    [one] => format!("“{one}”"),
                    many => many
                        .iter()
                        .map(|folder| format!("“{folder}”"))
                        .collect::<Vec<_>>()
                        .join(", "),
                };
                format!(
                    "“{reference}” is not in {place}. Put it beside the archive, or choose it. The archive was not changed."
                )
            }
            Self::SidecarDenied {
                reference,
                reason,
                selectable,
                ..
            } => {
                if *selectable {
                    format!(
                        "“{reference}” was not opened: {} Choose the file itself to use it. The archive was not changed.",
                        sentence(reason)
                    )
                } else {
                    format!(
                        "“{reference}” was not opened: {} ArcForge opens only files beside the archive, by plain name. The archive was not changed.",
                        sentence(reason)
                    )
                }
            }
            Self::MemoryNeeded { needed, limit } => {
                let (needed, bound) = memory_labels(*needed, limit.bytes());
                match limit {
                    MemoryLimit::Available { .. } => format!(
                        "Decoding it needs {needed} of memory for its dictionary, window or header, and {bound} is available now. ArcForge can go on; the computer may then move memory to disk and slow down."
                    ),
                    MemoryLimit::Unmeasured { .. } => format!(
                        "Decoding it needs {needed} of memory for its dictionary, window or header, and ArcForge could not measure the memory available. ArcForge can go on; if that much is not free, the computer may move memory to disk and slow down."
                    ),
                    MemoryLimit::Allowed { .. } => format!(
                        "Decoding it needs {needed} of memory for its dictionary, window or header, more than the {bound} allowed."
                    ),
                    MemoryLimit::Background { .. } => format!(
                        "Decoding it needs {needed} of memory for its dictionary, window or header, more than the {bound} that work in the background takes. Open it to read it."
                    ),
                    MemoryLimit::Unasked { .. } => format!(
                        "Decoding it needs {needed} of memory for its dictionary. Like RAR, ArcForge takes more than {bound} for a dictionary only when you allow it."
                    ),
                }
            }
            Self::Other { reason } => sentence(reason),
        }
    }

    /// Scan for Entries can list what the local headers describe.
    pub fn can_scan(&self) -> bool {
        matches!(self, Self::Incomplete | Self::Damaged { .. })
    }

    /// The format that lists the files inside a document that is no archive,
    /// when it is opened as that format: `pdf` for a PDF. A document never
    /// opens like this on its own.
    pub fn contents_format(&self) -> Option<&'static str> {
        match self {
            Self::NotArchive {
                content: Some("a PDF document"),
            } if EVERY_FORMAT => Some("pdf"),
            _ => None,
        }
    }

    /// A file name whose extension the platforms map to the usual
    /// application for what the file contains, such as "document.pdf", so
    /// the file can be opened by its content rather than by its own name: a
    /// PDF named "report.zip" goes to the PDF viewer, not back to an
    /// archiver. None for programs and installers, which must not be run
    /// from here, and for kinds without one safe application (databases,
    /// web pages, older Office files, which share their format with
    /// installers, and disk images).
    pub fn type_example(&self) -> Option<&'static str> {
        match self {
            Self::NotArchive {
                content: Some(content),
            }
            | Self::InterpretationRequired {
                content: Some(content),
                ..
            } => match *content {
                "a PDF document" => Some("document.pdf"),
                "a PNG image" => Some("image.png"),
                "a JPEG image" => Some("image.jpg"),
                "a GIF image" => Some("image.gif"),
                "a TIFF image" => Some("image.tiff"),
                "a WebP image" => Some("image.webp"),
                "an MP3 audio file" => Some("audio.mp3"),
                "a FLAC audio file" => Some("audio.flac"),
                "a WAV audio file" => Some("audio.wav"),
                "an Ogg media file" => Some("media.ogg"),
                "an RTF document" => Some("document.rtf"),
                "a text file" => Some("notes.txt"),
                _ => None,
            },
            // Another application may repair the file or ask for its
            // password, and one that opens it is worth offering.
            Self::UnsupportedFormat { format }
            | Self::BrokenArchive { format, .. }
            | Self::PasswordRequired {
                format: Some(format),
            } => match *format {
                PDF_DOCUMENT => Some("document.pdf"),
                "7-Zip" => Some("archive.7z"),
                "RAR" => Some("archive.rar"),
                "gzip" => Some("archive.gz"),
                "bzip2" => Some("archive.bz2"),
                "xz" => Some("archive.xz"),
                "Zstandard" => Some("archive.zst"),
                "Microsoft Cabinet" => Some("archive.cab"),
                "Windows Imaging" => Some("archive.wim"),
                "ARJ" => Some("archive.arj"),
                "ACE" => Some("archive.ace"),
                "lzip" => Some("archive.lz"),
                "LZ4" => Some("archive.lz4"),
                "lzop" => Some("archive.lzo"),
                "tar" => Some("archive.tar"),
                "LHA" => Some("archive.lzh"),
                // XAR is also the macOS installer package, RPM a Linux
                // package, ar a Debian package, ISO a disk image. The
                // viewer of CHM files on Windows runs scripts from them.
                _ => None,
            },
            _ => None,
        }
    }

    /// The CLI's exit code: each case its own, after the general archive
    /// failure, 4.
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Empty => 5,
            Self::NotArchive { .. } => 6,
            Self::UnsupportedFormat { .. }
            | Self::NeedsLevel { .. }
            | Self::UnsupportedLayout { .. } => 7,
            Self::Incomplete => 8,
            Self::Damaged { .. } | Self::BrokenArchive { .. } => 9,
            // 10 to 12 belong to test and hash reports.
            Self::ProviderUnavailable { .. } => 13,
            Self::WrongPassword { .. } => 14,
            Self::PasswordRequired { .. } => 15,
            Self::InterpretationRequired { .. } => 16,
            Self::MissingSidecar { .. } => 17,
            Self::SidecarDenied { .. } => 18,
            Self::Unreadable { .. }
            | Self::Changed
            | Self::MemoryNeeded { .. }
            | Self::Other { .. } => 4,
        }
    }
}

/// Say why `path` failed to open with `error`, from the file's content.
/// Reads at most the first 68 KiB and the last 64 KiB of the file.
pub fn diagnose_open(path: &Path, error: &ArchiveError) -> OpenDiagnosis {
    let mut diagnosis = diagnose(
        error,
        &|| sniff(path),
        super::source::split_zip::recognized(path),
    );
    if matches!(
        diagnosis.failure,
        OpenFailure::NotArchive { .. }
            | OpenFailure::BrokenArchive { .. }
            | OpenFailure::Damaged { .. }
            | OpenFailure::Incomplete
    ) {
        diagnosis.hint = super::source::missing_part(path);
    }
    diagnosis
}

/// Whether the file at `path` starts an archive.
pub(super) fn is_archive(path: &Path) -> bool {
    sniff(path).is_ok_and(|found| matches!(found.content, Content::Zip | Content::Archive(_)))
}

/// What `error` means for an archive that is open, such as a file beside it that is
/// missing. Nothing is read, so a host can ask on its event loop.
pub fn diagnose_opened(error: &ArchiveError) -> OpenDiagnosis {
    diagnose(error, &|| Err(io::ErrorKind::Unsupported.into()), false)
}

/// Say why `source` failed to open with `error`, as [`diagnose_open`]
/// says it for a file: the private copy of an entry opened as an archive
/// (#54) is classified as the same bytes in a file would be.
pub fn diagnose_source(
    source: &dyn super::source::ReadSource,
    error: &ArchiveError,
) -> OpenDiagnosis {
    diagnose(error, &|| sniff_source(source), false)
}

fn diagnose(
    error: &ArchiveError,
    sniff: &dyn Fn() -> io::Result<Found>,
    split_zip: bool,
) -> OpenDiagnosis {
    let technical = error.to_string();
    let failure = match error {
        ArchiveError::Io(reason) => OpenFailure::Unreadable {
            reason: plain_io(reason),
        },
        ArchiveError::Cancelled | ArchiveError::LimitExceeded(_) => OpenFailure::Other {
            reason: technical.clone(),
        },
        // A change is not damage, whatever the file's bytes are now.
        ArchiveError::SourceChanged => OpenFailure::Changed,
        ArchiveError::MemoryNeeded { needed, limit } => OpenFailure::MemoryNeeded {
            needed: *needed,
            limit: *limit,
        },
        ArchiveError::UnsupportedLayout(layout) => {
            OpenFailure::UnsupportedLayout { layout: *layout }
        }
        ArchiveError::NeedsLevel { label, level, .. } => OpenFailure::NeedsLevel {
            label: label.clone(),
            level: *level,
        },
        ArchiveError::ProviderUnavailable { provider, reason } => {
            OpenFailure::ProviderUnavailable {
                provider: provider.clone(),
                reason: reason.clone(),
            }
        }
        ArchiveError::WrongPassword { evidence, .. } => OpenFailure::WrongPassword {
            evidence: *evidence,
        },
        ArchiveError::InterpretationRequired {
            interpretations, ..
        } => OpenFailure::InterpretationRequired {
            interpretations: interpretations.clone(),
            content: match sniff().map(|found| found.content) {
                Ok(Content::Other(content)) => Some(content),
                _ => None,
            },
        },
        ArchiveError::MissingSidecar {
            kind,
            reference,
            searched,
            native,
        } => OpenFailure::MissingSidecar {
            kind: kind.clone(),
            reference: reference.clone(),
            searched: searched.clone(),
            native: (**native).clone(),
        },
        ArchiveError::SidecarDenied {
            kind,
            reference,
            reason,
            selectable,
            native,
        } => OpenFailure::SidecarDenied {
            kind: kind.clone(),
            reference: reference.clone(),
            reason: reason.clone(),
            selectable: *selectable,
            native: (**native).clone(),
        },
        // A split ZIP's files do not each start or end as a ZIP: the set
        // they make is what is damaged, and Scan for Entries does not read
        // one file of it.
        ArchiveError::InvalidArchive(problem) if split_zip => OpenFailure::BrokenArchive {
            format: "split ZIP",
            problem: problem.clone(),
        },
        ArchiveError::PasswordRequired { .. } => OpenFailure::PasswordRequired {
            format: match sniff().map(|found| found.content) {
                Ok(Content::Archive(format)) => Some(format),
                _ => None,
            },
        },
        _ => match sniff() {
            Ok(found) => classify(found, error),
            Err(error) => OpenFailure::Unreadable {
                reason: plain_io(&error.to_string()),
            },
        },
    };
    OpenDiagnosis {
        failure,
        technical,
        hint: None,
    }
}

/// The support record for a format `recognize` names.
fn format_record(format: &str) -> Option<&'static super::support::FormatRecord> {
    let id = match format {
        "7-Zip" => "7z",
        "RAR" => "rar",
        "gzip" => "gzip",
        "bzip2" => "bzip2",
        "xz" => "xz",
        "Zstandard" => "zstd",
        "Microsoft Cabinet" => "cab",
        "Windows Imaging" => "wim",
        "OLE compound file" => "ole-cfb",
        "PE program" => "pe",
        "object file" => "object-files",
        "Intel HEX" => "ihex",
        "UEFI firmware" => "uefi",
        "Quake PAK" | "Quake WAD2" | "GoldSrc WAD3" | "Doom WAD" => "quake-pak",
        "Valve VPK" => "vpk",
        "Source map" => "bsp",
        "FreeSpace VP" => "freespace-vp",
        "Homeworld BIG" => "homeworld-big",
        "Relic SGA" => "relic-sga",
        "Godot PCK" => "godot-pck",
        "MPQ" => "mpq",
        "Unity" => "unity",
        "Ren'Py RPA" => "renpy",
        "RPG Maker" => "rpg-maker",
        "ASAR" => "asar",
        "MBR partition table" => "mbr",
        "GUID partition table" => "gpt",
        "Apple partition map" => "apm",
        "FAT volume" => "fat",
        "exFAT volume" => "exfat",
        "NTFS volume" => "ntfs",
        "ext2 volume" => "ext2",
        "ext3 volume" => "ext3",
        "ext4 volume" => "ext4",
        "XFS volume" => "xfs",
        "Btrfs volume" => "btrfs",
        "LVM physical volume" => "lvm",
        "HFS volume" => "hfs",
        "HFS+ volume" => "hfsplus",
        "HFSX volume" => "hfsx",
        "APFS container" => "apfs",
        "VirtualBox disk image" => "vdi",
        "Virtual hard disk" => "vhd",
        "Hyper-V disk image" => "vhdx",
        "VMware disk image" => "vmdk",
        "QCOW disk image" => "qcow",
        "QCOW2 disk image" => "qcow2",
        "DMG (UDIF)" => "dmg",
        "CramFS volume" => "cramfs",
        "SquashFS volume" => "squashfs",
        "InstallShield Cabinet" => "installshield-cab",
        "InstallShield 3" => "installshield-z",
        "XAR" => "xar",
        "ar" => "ar",
        "Apple Archive" => "aar",
        "CPIO" => "cpio",
        "ARJ" => "arj",
        "ACE" => "ace",
        "CHM" => "chm",
        "LHA" => "lha",
        "lzip" => "lzip",
        "LZ4" => "lz4",
        "lzop" => "lzop",
        "SZDD" => "szdd",
        "RPM" => "rpm",
        // TAR has a record per layout; one provider reads all three.
        "tar" => "tar-ustar",
        "ISO disk image" | "ISO 9660 image" => "iso9660",
        "UDF image" => "udf",
        "CUE sheet" => "cue",
        "Nero image" => "nrg",
        "Alcohol 120% image" => "mds",
        "ISZ image" => "isz",
        "Raw CD sectors" => "cd-sectors",
        "email message" => "eml",
        "MHTML web archive" => "mht",
        "mailbox" => "mbox",
        "TNEF winmail.dat" => "tnef",
        "The Bat! message base" => "tbb",
        "Outlook" => "pst",
        "BinHex" => "binhex",
        "MacBinary" => "macbinary",
        "AppleSingle" => "applesingle",
        "AppleDouble" => "appledouble",
        "StuffIt" => "stuffit",
        "StuffIt X" => "stuffit-x",
        _ => return None,
    };
    super::support::format_record(id)
}

/// Whether a registered provider opens this format, so a failure says
/// something about the file rather than about ArcForge.
fn opened_here(format: &str) -> bool {
    EVERY_FORMAT && format_record(format).is_some_and(|record| record.provider.is_some())
}

/// The issues that own a recognized but unopened format, from the support
/// records.
fn planned_issues(format: &str) -> Option<String> {
    let record = format_record(format)?;
    let issues: Vec<_> = record
        .pending
        .iter()
        .map(|issue| format!("#{issue}"))
        .collect();
    (!issues.is_empty()).then(|| issues.join(", "))
}

/// What the start and end of a file show.
#[derive(Debug, Eq, PartialEq)]
struct Found {
    length: u64,
    content: Content,
    /// The end record of a ZIP is somewhere in the last 64 KiB.
    end_record: bool,
}

#[derive(Debug, Eq, PartialEq)]
enum Content {
    Zip,
    Archive(&'static str),
    #[cfg(arcforge_variant = "unpacker-free")]
    BrokenHeader(&'static str),
    Other(&'static str),
    Unknown,
}

fn sniff(path: &Path) -> io::Result<Found> {
    // A FIFO or a device chosen as the archive is not waited on.
    let mut file = super::source::open_regular(path)?;
    let length = file.metadata()?.len();
    let mut head = Vec::with_capacity(HEAD);
    (&mut file).take(HEAD as u64).read_to_end(&mut head)?;
    let tail_start = length.saturating_sub(TAIL);
    file.seek(SeekFrom::Start(tail_start))?;
    let mut tail = Vec::new();
    (&mut file).take(TAIL).read_to_end(&mut tail)?;
    Ok(Found {
        length,
        content: recognize(&head),
        end_record: tail.windows(4).any(|window| window == b"PK\x05\x06"),
    })
}

/// [`sniff`] for bytes that are not a file of their own.
fn sniff_source(source: &dyn super::source::ReadSource) -> io::Result<Found> {
    let read = |offset: u64, length: usize| -> io::Result<Vec<u8>> {
        let mut bytes = vec![0; length];
        let mut filled = 0;
        while filled < length {
            let count = source
                .read_at(offset + filled as u64, &mut bytes[filled..])
                .map_err(|error| io::Error::other(error.to_string()))?;
            if count == 0 {
                break;
            }
            filled += count;
        }
        bytes.truncate(filled);
        Ok(bytes)
    };
    let length = source.len();
    let head = read(0, usize::try_from(length.min(HEAD as u64)).unwrap_or(HEAD))?;
    let tail_start = length.saturating_sub(TAIL);
    let tail = read(
        tail_start,
        usize::try_from(length - tail_start).unwrap_or(0),
    )?;
    Ok(Found {
        length,
        content: recognize(&head),
        end_record: tail.windows(4).any(|window| window == b"PK\x05\x06"),
    })
}

fn classify(found: Found, error: &ArchiveError) -> OpenFailure {
    if found.length == 0 {
        return OpenFailure::Empty;
    }
    match found.content {
        Content::Zip if !found.end_record => OpenFailure::Incomplete,
        Content::Zip => OpenFailure::Damaged {
            problem: zip_problem(error),
        },
        Content::Archive(format) if opened_here(format) => match error {
            ArchiveError::InvalidArchive(problem) => OpenFailure::BrokenArchive {
                format,
                problem: problem.clone(),
            },
            // Its signature names a format ArcForge reads, and no reader
            // took it: the header that would make it one is damaged.
            _ if *error == super::registry::unrecognized() => OpenFailure::BrokenArchive {
                format,
                problem: format!("its {format} header is not valid"),
            },
            ArchiveError::Unsupported(reason) => OpenFailure::Other {
                reason: capitalized(reason),
            },
            other => OpenFailure::Other {
                reason: other.to_string(),
            },
        },
        #[cfg(arcforge_variant = "unpacker-free")]
        Content::BrokenHeader(format) => OpenFailure::BrokenArchive {
            format,
            problem: "the header is incomplete or invalid".into(),
        },
        Content::Archive(format) => OpenFailure::UnsupportedFormat { format },
        // Only a document that was opened as the list of its files gets this
        // far with an error of its reader.
        Content::Other("a PDF document") if *error != super::registry::unrecognized() => {
            match error {
                ArchiveError::InvalidArchive(problem) => OpenFailure::BrokenArchive {
                    format: PDF_DOCUMENT,
                    problem: problem.clone(),
                },
                ArchiveError::Unsupported(reason) => OpenFailure::Other {
                    reason: capitalized(reason),
                },
                other => OpenFailure::Other {
                    reason: other.to_string(),
                },
            }
        }
        Content::Other(content) => OpenFailure::NotArchive {
            content: Some(content),
        },
        Content::Unknown => match error {
            // A reader took the file by its name and says why it cannot read
            // it, as for an encrypted base of The Bat!.
            ArchiveError::Unsupported(reason) if *error != super::registry::unrecognized() => {
                OpenFailure::Other {
                    reason: capitalized(reason),
                }
            }
            _ => OpenFailure::NotArchive { content: None },
        },
    }
}

/// The provider's reason without its category prefix, which the summary
/// already gives.
fn zip_problem(error: &ArchiveError) -> String {
    match error {
        ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason) => {
            if *error == super::provider::no_end_record() {
                "its end record does not fit what is before it".into()
            } else {
                reason.clone()
            }
        }
        other => other.to_string(),
    }
}

fn capitalized(reason: &str) -> String {
    let mut chars = reason.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn plain_io(reason: &str) -> String {
    let reason = reason
        .strip_prefix("archive I/O failed: ")
        .unwrap_or(reason);
    if super::source::too_many_open_files(reason) {
        return "ArcForge or the system has as many files open as it may. Close some windows, and open the file again.".into();
    }
    let mut chars = reason.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "The file could not be read".into(),
    }
}

/// The first bytes of a program: a Windows or DOS executable, a Linux ELF
/// file, and a thin or universal macOS Mach-O file.
const PROGRAMS: [(&[u8], &str); 10] = [
    (b"MZ", "a Windows program"),
    (b"\x7fELF", "a Linux program"),
    (b"\xcf\xfa\xed\xfe", "a macOS program"),
    (b"\xca\xfe\xba\xbe", "a macOS program"),
    (b"\xce\xfa\xed\xfe", "a macOS program"),
    (b"\xfe\xed\xfa\xce", "a macOS program"),
    (b"\xfe\xed\xfa\xcf", "a macOS program"),
    (b"\xca\xfe\xba\xbf", "a macOS program"),
    (b"\xbe\xba\xfe\xca", "a macOS program"),
    (b"\xbf\xba\xfe\xca", "a macOS program"),
];

/// The kind of program a file is, from its first bytes, as the diagnosis
/// names it. A self-extracting archive starts with a program too.
pub(super) fn program_kind(head: &[u8]) -> Option<&'static str> {
    PROGRAMS
        .iter()
        .find(|(signature, _)| head.starts_with(signature))
        .map(|&(_, kind)| kind)
}

/// Whether `head` starts with a member of LHA, LArc or PMarc. An edition
/// without the reader still names the format. The five bytes of a method are
/// enough for the first two; PMarc also needs the checksum of its header.
fn lha_member(head: &[u8]) -> bool {
    match head.get(2..7) {
        Some([b'-', b'l', b'h', _, b'-'] | [b'-', b'l', b'z', b's' | b'4' | b'5', b'-']) => true,
        Some([b'-', b'p', b'm', _, b'-']) => {
            head.get(2..2 + usize::from(head[0])).is_some_and(|header| {
                header.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) == head[1]
            })
        }
        _ => false,
    }
}

/// Whether `head` starts as an ASAR archive does: with lengths that fit each
/// other and a JSON object.
fn asar(head: &[u8]) -> bool {
    let word = |at: usize| {
        let bytes = head.get(at..at + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    word(0) == Some(4)
        && word(4).is_some_and(|length| length.checked_sub(4) == word(8))
        && head.get(16) == Some(&b'{')
}

/// Recognize a file by its first bytes. Archives come first, so a ZIP
/// container such as an EPUB or a Word document reads as a ZIP.
fn recognize(head: &[u8]) -> Content {
    let starts = |signature: &[u8]| head.starts_with(signature);
    let at = |offset: usize, signature: &[u8]| {
        head.get(offset..offset + signature.len()) == Some(signature)
    };
    if [b"PK\x03\x04", b"PK\x05\x06", b"PK\x07\x08", b"PK\x06\x06"]
        .iter()
        .any(|signature| starts(*signature))
    {
        return Content::Zip;
    }
    let archive = [
        (&b"7z\xbc\xaf\x27\x1c"[..], "7-Zip"),
        (b"Rar!\x1a\x07", "RAR"),
        (b"\x1f\x8b", "gzip"),
        (b"BZh", "bzip2"),
        (b"\xfd7zXZ\x00", "xz"),
        (b"\x28\xb5\x2f\xfd", "Zstandard"),
        (b"MSCF", "Microsoft Cabinet"),
        (b"MSWIM\0\0\0", "Windows Imaging"),
        (b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1", "OLE compound file"),
        // InstallShield's own cabinets and their headers, which are
        // no Microsoft cabinets.
        (b"ISc(", "InstallShield Cabinet"),
        (b"\x13\x5d\x65\x8c\x3a\x01\x02\x00", "InstallShield 3"),
        (b"GDPC", "Godot PCK"),
        (b"RPA-2.0 ", "Ren'Py RPA"),
        (b"RPA-3.0 ", "Ren'Py RPA"),
        (b"RGSSAD\0", "RPG Maker"),
        (b"MPQ\x1a", "MPQ"),
        (b"MPQ\x1b", "MPQ"),
        (b"UnityFS\0", "Unity"),
        (b"UnityRaw\0", "Unity"),
        (b"UnityWeb\0", "Unity"),
        (b"UnityWebData1.0\0", "Unity"),
        (b"xar!", "XAR"),
        (b"!<arch>\n", "ar"),
        (b"!<thin>\n", "ar"),
        (b"<bigaf>\n", "ar"),
        (b"<aiaff>\n", "ar"),
        (b"AA01", "Apple Archive"),
        (b"YAA1", "Apple Archive"),
        (b"070701", "CPIO"),
        (b"070702", "CPIO"),
        (b"070707", "CPIO"),
        (b"\x60\xea", "ARJ"),
        (b"ArC\x01", "FreeArc"),
        (b"StuffIt!", "StuffIt X"),
        (b"StuffIt?", "StuffIt X"),
        (b"ITSF", "CHM"),
        (b"LZIP", "lzip"),
        (b"\x04\x22\x4d\x18", "LZ4"),
        (b"\x02\x21\x4c\x18", "LZ4"),
        (b"\x89LZO\0\r\n\x1a\n", "lzop"),
        (b"SZDD\x88\xf0\x27\x33", "SZDD"),
        (b"KWAJ\x88\xf0\x27\xd1", "KWAJ"),
        (b"\xed\xab\xee\xdb", "RPM"),
        (b"\x34\x12\xaa\x55", "Valve VPK"),
        (b"VBSP", "Source map"),
        (b"VPVP", "FreeSpace VP"),
        (b"RBF1.23", "Homeworld BIG"),
        (b"_ARCHIVE", "Relic SGA"),
        (b"!BDN", "Outlook"),
    ];
    if let Some(pair) = archive.iter().find(|(signature, _)| starts(signature)) {
        let format = pair.1;
        // A signature identifies the family. It cannot establish that the main
        // app opens a truncated file. Keep these checks independent of the
        // omitted readers, and do not offer a product for an Outlook PAB.
        #[cfg(arcforge_variant = "unpacker-free")]
        if unpacker_referral(format).is_some() {
            let invalid = match format {
                // Match the header sizes and supported versions in outlook/database.rs.
                "Outlook" if head.len() < 12 => true,
                "Outlook" => match (&head[8..10], u16::from_le_bytes([head[10], head[11]])) {
                    (b"SM", 14 | 15) => head.len() < 512,
                    (b"SM" | b"SO", 16..=23 | 36) => head.len() < 564,
                    _ => return Content::Archive("other Outlook"),
                },
                "RAR" => head.len() < 14 || !(head[6] == 0 || head[6..8] == [1, 0]),
                "7-Zip" => head.len() < 32,
                "xz" => head.len() < 32 || head[6] != 0,
                "bzip2" => head.len() < 14 || !matches!(head[3], b'1'..=b'9'),
                "gzip" => head.len() < 18 || head[2] != 8,
                "OLE compound file" => head.len() < 512,
                _ => head.len() <= pair.0.len(),
            };
            if invalid {
                return Content::BrokenHeader(format);
            }
        }
        return Content::Archive(format);
    }
    if at(257, b"ustar") {
        return Content::Archive("tar");
    }
    if at(0x8001, b"CD001") {
        return Content::Archive("ISO disk image");
    }
    if at(7, b"**ACE**") {
        return Content::Archive("ACE");
    }
    if lha_member(head) {
        return Content::Archive("LHA");
    }
    if asar(head) {
        return Content::Archive("ASAR");
    }
    let other = [
        (&b"\x89PNG\r\n\x1a\n"[..], "a PNG image"),
        (b"\xff\xd8\xff", "a JPEG image"),
        (b"GIF87a", "a GIF image"),
        (b"GIF89a", "a GIF image"),
        (b"II*\x00", "a TIFF image"),
        (b"MM\x00*", "a TIFF image"),
        (b"SQLite format 3\x00", "an SQLite database"),
        (
            b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1",
            "an older Microsoft Office document",
        ),
        (b"ID3", "an MP3 audio file"),
        (b"OggS", "an Ogg media file"),
        (b"fLaC", "a FLAC audio file"),
        (b"{\\rtf", "an RTF document"),
    ];
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    if let Some(kind) = super::views::signature(head) {
        return Content::Archive(kind);
    }
    if let Some(kind) = super::unread_images::name(head) {
        return Content::Archive(kind);
    }
    if let Some(content) = program_kind(head) {
        return Content::Other(content);
    }
    if let Some((_, content)) = other.iter().find(|(signature, _)| starts(signature)) {
        return Content::Other(content);
    }
    if at(8, b"WEBP") && starts(b"RIFF") {
        return Content::Other("a WebP image");
    }
    if at(8, b"WAVE") && starts(b"RIFF") {
        return Content::Other("a WAV audio file");
    }
    if at(4, b"ftyp") {
        return Content::Other("a video or audio file");
    }
    if is_pdf(head) {
        return Content::Other("a PDF document");
    }
    // A long text can end with a few bytes of something else.
    let text = &head[..head.len().min(32 * 1024)];
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    if !text.is_empty() && text_like(text) {
        let lower = text
            .iter()
            .take(256)
            .map(u8::to_ascii_lowercase)
            .collect::<Vec<_>>();
        let trimmed = lower.trim_ascii_start();
        if trimmed.starts_with(b"<!doctype html") || trimmed.starts_with(b"<html") {
            return Content::Other("a web page");
        }
        if trimmed.starts_with(b"<?xml") || trimmed.starts_with(b"<svg") {
            return Content::Other("an XML document");
        }
        return Content::Other("a text file");
    }
    Content::Unknown
}

/// Whether the file is a PDF. Some have the header of a mail or of a download
/// before the document, and PDF viewers open them.
fn is_pdf(head: &[u8]) -> bool {
    const MARK: &[u8] = b"%PDF-";
    if head.starts_with(MARK) {
        return true;
    }
    let start = &head[..head.len().min(1024)];
    let Some(at) = start.windows(MARK.len()).position(|bytes| bytes == MARK) else {
        return false;
    };
    // A text about PDF has the mark too, and no version or objects after it.
    let rest = &head[at + MARK.len()..];
    let is_version = matches!(rest, [b'1'..=b'2', b'.', b'0'..=b'9', ..]);
    is_version && rest.windows(4).any(|bytes| bytes == b" obj")
}

/// UTF-8 without control characters other than whitespace. The head may end
/// inside a character.
fn text_like(bytes: &[u8]) -> bool {
    let valid = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) if error.error_len().is_none() => {
            match std::str::from_utf8(&bytes[..error.valid_up_to()]) {
                Ok(text) => text,
                Err(_) => return false,
            }
        }
        Err(_) => return false,
    };
    valid.chars().all(|character| {
        !character.is_control() || matches!(character, '\n' | '\r' | '\t' | '\x0c')
    })
}

/// `text` with one final period, for a reason a provider wrote with or
/// without one. Its first word stays as written: a reason may begin with a
/// name such as libarchive or a path.
pub(crate) fn sentence(text: &str) -> String {
    let mut out = text.trim().to_owned();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(bytes: &[u8]) -> Found {
        use std::sync::atomic::{AtomicU64, Ordering};
        // Two tests can look at the same bytes at one time.
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let folder = std::env::temp_dir().join(format!(
            "arcforge-diagnosis-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("{:x}.bin", crc32fast::hash(bytes)));
        std::fs::write(&path, bytes).unwrap();
        let found = sniff(&path).unwrap();
        let _ = std::fs::remove_dir_all(&folder);
        found
    }

    fn failure(bytes: &[u8], error: ArchiveError) -> OpenFailure {
        classify(found(bytes), &error)
    }

    fn unrecognized() -> ArchiveError {
        ArchiveError::Unsupported("no registered provider recognized this archive".into())
    }

    #[test]
    fn a_member_of_lha_larc_or_pmarc_is_named() {
        for (method, checked, lha) in [
            (b"-lh5-", false, true),
            (b"-lz5-", false, true),
            (b"-lz9-", true, false),
            (b"-pm2-", true, true),
            (b"-pm2-", false, false),
        ] {
            let mut head = vec![method.len() as u8, u8::from(!checked)];
            head[1] = method.iter().fold(head[1], |sum, b| sum.wrapping_add(*b));
            head.extend_from_slice(method);
            assert_eq!(lha_member(&head), lha, "{head:?}");
        }
    }

    #[test]
    fn a_damaged_game_resource_file_is_not_called_unsupported() {
        for (header, format) in [
            (&b"PACK\x0c\0\0\0\x40\0\0\0"[..], "Quake PAK"),
            (b"WAD2\x01\0\0\0\x0c\0\0\0", "Quake WAD2"),
            (b"WAD3\x01\0\0\0\x0c\0\0\0", "GoldSrc WAD3"),
            (b"\x34\x12\xaa\x55\x02\0\0\0\x40\0\0\0", "Valve VPK"),
            (b"VBSP\x14\0\0\0\x0c\x04\0\0", "Source map"),
            (b"VPVP\x02\0\0\0\x10\0\0\0", "FreeSpace VP"),
            (b"RBF1.23\x01\0\0\0\x01\0\0\0", "Homeworld BIG"),
            (b"_ARCHIVE\x02\0\0\0", "Relic SGA"),
        ] {
            let problem = "the directory is cut short".to_owned();
            assert_eq!(
                failure(header, ArchiveError::InvalidArchive(problem.clone())),
                OpenFailure::BrokenArchive { format, problem }
            );
        }
    }

    #[test]
    fn content_decides_and_not_the_extension() {
        assert_eq!(failure(b"", unrecognized()), OpenFailure::Empty);
        assert_eq!(
            failure(b"%PDF-1.7\n...", unrecognized()),
            OpenFailure::NotArchive {
                content: Some("a PDF document")
            }
        );
        assert_eq!(
            failure(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", unrecognized()),
            OpenFailure::NotArchive {
                content: Some("a PNG image")
            }
        );
        assert_eq!(
            failure(b"plain notes\nsecond line\n", unrecognized()),
            OpenFailure::NotArchive {
                content: Some("a text file")
            }
        );
        let long = [&b"dnl a macro\n".repeat(3000)[..], &[0; 8]].concat();
        assert_eq!(
            failure(&long, unrecognized()),
            OpenFailure::NotArchive {
                content: Some("a text file")
            }
        );
        assert_eq!(
            failure(&[0, 1, 2, 3, 0xfe, 0x80, 0x90], unrecognized()),
            OpenFailure::NotArchive { content: None }
        );
        assert_eq!(
            failure(
                b"7z\xbc\xaf\x27\x1c\0\x04rest",
                ArchiveError::InvalidArchive("the start header is cut short".into())
            ),
            OpenFailure::BrokenArchive {
                format: "7-Zip",
                problem: "the start header is cut short".into()
            }
        );
        assert_eq!(
            failure(b"\x60\xea\x26\0rest", unrecognized()),
            OpenFailure::BrokenArchive {
                format: "ARJ",
                problem: "its ARJ header is not valid".into()
            }
        );
        assert_eq!(
            failure(b"\x26\x8f\x1b\0\0\0\x81**ACE**rest", unrecognized()),
            OpenFailure::BrokenArchive {
                format: "ACE",
                problem: "its ACE header is not valid".into()
            }
        );
        // An InstallShield cabinet is named, and is no Microsoft cabinet.
        assert_eq!(
            failure(b"ISc(\x04\x02\0\x01rest", unrecognized()),
            OpenFailure::BrokenArchive {
                format: "InstallShield Cabinet",
                problem: "its InstallShield Cabinet header is not valid".into()
            }
        );
        assert_eq!(
            failure(b"StuffIt!rest", unrecognized()),
            OpenFailure::UnsupportedFormat {
                format: "StuffIt X"
            }
        );
        // It has the extension of ARC, which ArcForge opens.
        assert_eq!(
            failure(b"ArC\x01rest", unrecognized()),
            OpenFailure::UnsupportedFormat { format: "FreeArc" }
        );
        let planned = OpenFailure::UnsupportedFormat {
            format: "StuffIt X",
        };
        assert!(planned.explanation().contains("is planned (#"));
        assert_eq!(
            planned.summary("photos.sitx"),
            "“photos.sitx” is a StuffIt X archive, which ArcForge cannot open yet."
        );
        // ArcForge reads Microsoft cabinets (#86): one that fails to open
        // is damaged.
        assert_eq!(
            failure(
                b"MSCF\0\0\0\0rest",
                ArchiveError::InvalidArchive("the file is shorter than a cabinet header".into())
            ),
            OpenFailure::BrokenArchive {
                format: "Microsoft Cabinet",
                problem: "the file is shorter than a cabinet header".into()
            }
        );
        // A format ArcForge opens that fails to open is a damaged file,
        // not a missing feature.
        assert_eq!(
            failure(
                b"Rar!\x1a\x07\x01\0rest",
                ArchiveError::InvalidArchive("the main header is cut short".into())
            ),
            OpenFailure::BrokenArchive {
                format: "RAR",
                problem: "the main header is cut short".into()
            }
        );
        // ArcForge reads TAR, so a TAR header no reader takes is damage
        // (#672), and so is a 7z or RAR signature whose reader refused it.
        let mut tar = vec![0; 512];
        tar[..9].copy_from_slice(b"notes.txt");
        tar[257..262].copy_from_slice(b"ustar");
        assert_eq!(
            failure(&tar, unrecognized()),
            OpenFailure::BrokenArchive {
                format: "tar",
                problem: "its tar header is not valid".into()
            }
        );
    }

    #[test]
    fn a_pdf_after_other_bytes_is_a_pdf() {
        let document = "%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n";
        for (before, is_pdf) in [
            ("Content-Type: application/pdf\r\n\r\n".to_owned(), true),
            ("\0".repeat(1019), true),
            ("\0".repeat(1020), false),
        ] {
            let failure = failure((before.clone() + document).as_bytes(), unrecognized());
            let content = Some("a PDF document");
            let found = failure == OpenFailure::NotArchive { content };
            assert_eq!(found, is_pdf, "{before:?}: {failure:?}");
        }
        // A text about the format is a text.
        let content = Some("a text file");
        assert_eq!(
            failure(
                b"A PDF starts with %PDF-1.7, for example.\n",
                unrecognized()
            ),
            OpenFailure::NotArchive { content }
        );
    }

    #[test]
    fn a_zip_without_its_end_is_incomplete_and_with_it_damaged() {
        let local = b"PK\x03\x04\x14\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0a";
        let missing_end = super::super::provider::no_end_record();
        assert_eq!(failure(local, missing_end), OpenFailure::Incomplete);

        let mut damaged = local.to_vec();
        damaged.extend_from_slice(b"PK\x05\x06\0\0\0\0\x01\0\x01\0\x2e\0\0\0\xff\xff\0\0\0\0");
        let error = ArchiveError::InvalidArchive("central directory offset is out of range".into());
        assert_eq!(
            failure(&damaged, error),
            OpenFailure::Damaged {
                problem: "central directory offset is out of range".into()
            }
        );
    }

    #[test]
    #[cfg(not(arcforge_variant = "unpacker-free"))]
    fn a_pdf_offers_the_list_of_its_files_until_that_fails() {
        let document = failure(b"%PDF-1.7\n...", unrecognized());
        assert_eq!(document.contents_format(), Some("pdf"));
        assert_eq!(
            document.summary("report.pdf"),
            "“report.pdf” is not an archive, but ArcForge can look inside."
        );
        assert!(
            document
                .explanation()
                .starts_with("This is a PDF document.")
        );
        assert!(document.explanation().contains("attachments"));
        let problem = "the encryption record of the PDF is damaged".to_owned();
        let broken = failure(
            b"%PDF-1.7\n...",
            ArchiveError::InvalidArchive(problem.clone()),
        );
        assert_eq!(broken.contents_format(), None);
        assert!(!broken.summary("report.pdf").contains("look inside"));
        assert_eq!(broken.type_example(), Some("document.pdf"));
        assert!(broken.explanation().contains(&problem));
        assert!(!broken.explanation().contains("archive"));
        let image = failure(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR", unrecognized());
        assert_eq!(image.contents_format(), None);
    }

    #[test]
    fn each_case_has_its_own_exit_code_and_actions() {
        let cases = [
            OpenFailure::Empty,
            OpenFailure::NotArchive {
                content: Some("a PDF document"),
            },
            OpenFailure::UnsupportedFormat { format: "RAR" },
            OpenFailure::Incomplete,
            OpenFailure::Damaged {
                problem: "x".into(),
            },
        ];
        let codes: Vec<_> = cases.iter().map(OpenFailure::exit_code).collect();
        assert_eq!(codes, [5, 6, 7, 8, 9]);
        let scan: Vec<_> = cases.iter().map(OpenFailure::can_scan).collect();
        assert_eq!(scan, [false, false, false, true, true]);
        let elsewhere: Vec<_> = cases.iter().map(OpenFailure::type_example).collect();
        assert_eq!(
            elsewhere,
            [None, Some("document.pdf"), Some("archive.rar"), None, None]
        );
        // Programs and installers are never handed to an application.
        for content in ["a Windows program", "a Linux program", "a macOS program"] {
            let program = OpenFailure::NotArchive {
                content: Some(content),
            };
            assert_eq!(program.type_example(), None, "{content}");
            assert!(!program.explanation().contains("application"));
        }
        for format in ["XAR", "RPM", "ar", "ISO disk image"] {
            assert_eq!(
                OpenFailure::UnsupportedFormat { format }.type_example(),
                None,
                "{format}"
            );
        }
        for case in &cases {
            let summary = case.summary("file.bin");
            assert!(summary.contains("“file.bin”"), "{summary}");
            assert!(!summary.contains("(null)"));
            assert!(!case.explanation().is_empty());
        }
    }

    /// The answer for a format ArcForge does not open says what it does
    /// open: every family of the format records, so a new one cannot be
    /// left out (#716).
    #[test]
    fn an_unsupported_format_is_told_every_family_arcforge_opens() {
        use crate::archive::stream::StreamFormat;
        use crate::archive::support::{RECORDS, SupportOperation};
        let planned = OpenFailure::UnsupportedFormat {
            format: "StuffIt X",
        };
        let other = OpenFailure::UnsupportedFormat { format: "unknown" };
        assert_ne!(planned.explanation(), other.explanation());
        for record in RECORDS
            .iter()
            .filter(|record| record.status(SupportOperation::List).offered())
        {
            let family = match record.id {
                id if id.starts_with("zip") => "ZIP",
                id if id.starts_with("tar-") => "TAR",
                "7z" => "7z",
                "rar" => "RAR",
                "ar" => "AR",
                "aar" => "Apple Archive",
                "cpio" => "CPIO",
                "xar" => "XAR",
                "deb" => "DEB",
                "rpm" => "RPM",
                "pkg" => "macOS installer packages",
                "cab" => "CAB",
                "wim" => "Windows images (WIM and ESD)",
                "ole-cfb" => "OLE compound files",
                "msi" => "MSI and MSM databases",
                "nsis" => "NSIS",
                "inno" => "Inno Setup",
                "pe" => "PE resources",
                "object-files" => "object files",
                "ihex" => "Intel HEX records",
                "uefi" => "UEFI firmware files",
                "quake-pak" => "PAK and WAD files of Quake and Doom",
                "vpk" => "Valve VPK",
                "freespace-vp" => "FreeSpace VP",
                "homeworld-big" => "Homeworld BIG",
                "relic-sga" => "Relic SGA",
                "zanzarah" => "Zanzarah PAK archives",
                "egosoft-cat" => "Egosoft X catalogs",
                "egosoft-pck" => "packed files",
                "bsp" => "maps of Quake and Source games",
                "godot-pck" => "Godot PCK files",
                "mpq" => "MPQ archives",
                "unity" => "Unity bundles",
                "renpy" => "Ren'Py archives",
                "rpg-maker" => "RPG Maker archives",
                "asar" => "ASAR archives",
                "pdf" => "files inside PDF documents",
                "mbr" | "gpt" | "apm" | "raw-disk" | "fat" | "exfat" | "ntfs" | "ext2" | "ext3"
                | "ext4" | "xfs" | "btrfs" | "btrfs-subvolumes" | "hfs" | "hfsplus" | "hfsx"
                | "apfs" | "apfs-snapshots" | "lvm" | "vdi" | "vhd" | "vhdx" | "vmdk" | "qcow"
                | "qcow2" | "dmg" | "cramfs" | "squashfs" | "iso9660" | "udf" | "el-torito"
                | "disc-sessions" | "cue" | "nrg" | "mds" | "isz" | "cd-sectors" => "disk images",
                "eml" | "mht" | "mbox" | "tnef" | "tbb" => "saved mail and mailboxes",
                "pst" | "pst-ansi" | "ost" | "ost-2013" => "Outlook PST and OST files",
                "binhex" | "macbinary" | "applesingle" | "appledouble" => "classic Mac files",
                "lha" => "LHA and LZH archives",
                "stuffit" => "StuffIt archives",
                "arj" => "ARJ",
                "arc" => "ARC",
                "ace" => "ACE archives",
                "chm" => "CHM help files",
                "installshield-cab" => "InstallShield cabinets",
                "installshield-z" => "InstallShield 3 archives",
                "installshield-setup" => "InstallShield",
                "install4j" => "install4j",
                "wise" => "Wise",
                "createinstall" => "CreateInstall installers",
                id if StreamFormat::ALL.iter().any(|stream| stream.id() == id) => {
                    "single compressed files"
                }
                id => panic!("name the family of {id} here and in OPENED"),
            };
            for failure in [&planned, &other] {
                let text = failure.explanation();
                assert!(text.contains(family), "{} in {text:?}", record.id);
            }
        }
    }

    #[test]
    fn interpretations_and_sidecars_have_their_own_exit_codes_and_words() {
        let path = Path::new("/nonexistent/set.part1.rar");
        let missing = diagnose_open(
            path,
            &ArchiveError::MissingSidecar {
                kind: "volume 2".into(),
                reference: "set.part2.rar".into(),
                searched: vec!["/downloads".into()],
                native: Box::new("set.part2.rar".into()),
            },
        );
        assert_eq!(missing.failure.exit_code(), 17);
        assert_eq!(
            missing.failure.summary("set.part1.rar"),
            "“set.part1.rar” needs its volume 2, which is missing."
        );
        assert!(
            missing
                .failure
                .explanation()
                .contains("“set.part2.rar” is not in “/downloads”")
        );
        let json = serde_json::to_value(&missing).unwrap();
        assert_eq!(json["kind"], "missing_sidecar");
        assert_eq!(json["sidecar_kind"], "volume 2");

        let denied = |selectable| {
            diagnose_open(
                path,
                &ArchiveError::SidecarDenied {
                    kind: "backing file".into(),
                    reference: "../base.vhd".into(),
                    reason: "it leaves the folder with “..”".into(),
                    selectable,
                    native: Box::new("../base.vhd".into()),
                },
            )
            .failure
        };
        assert_eq!(denied(false).exit_code(), 18);
        assert!(denied(false).explanation().contains("by plain name"));
        assert!(
            denied(true)
                .explanation()
                .contains("Choose the file itself")
        );

        let choices = |count| OpenFailure::InterpretationRequired {
            interpretations: (0..count)
                .map(|offset| Interpretation {
                    id: format!("zip@{offset}"),
                    format: "zip".into(),
                    label: "ZIP".into(),
                    provider: "zip-rs".into(),
                    offset,
                    length: 10,
                    confidence: super::super::source::Confidence::Structure,
                    evidence: String::new(),
                    route: Default::default(),
                })
                .collect(),
            content: Some("a PNG image"),
        };
        // The image's application can still open an image with a ZIP
        // appended.
        assert_eq!(choices(1).type_example(), Some("image.png"));
        assert_eq!(choices(1).exit_code(), 16);
        assert_eq!(
            choices(1).summary("a.png"),
            "“a.png” has an archive inside it."
        );
        assert_eq!(
            choices(2).summary("a.exe"),
            "“a.exe” can be opened in more than one way."
        );
        // Interpretation IDs are for `--open-as` and Details, not the text.
        let explained = choices(2).explanation();
        assert!(explained.contains(", or as the "), "{explained}");
        assert!(!explained.contains('@'), "{explained}");
    }

    #[test]
    fn a_missing_file_is_unreadable_in_plain_words() {
        let error = ArchiveError::Io("No such file or directory (os error 2)".into());
        let diagnosis = diagnose_open(Path::new("/nonexistent/arcforge.zip"), &error);
        assert_eq!(
            diagnosis.failure,
            OpenFailure::Unreadable {
                reason: "No such file or directory (os error 2)".into()
            }
        );
        assert!(diagnosis.technical.contains("archive I/O failed"));
    }

    #[cfg(all(target_os = "macos", not(arcforge_variant = "unpacker-free")))]
    #[test]
    fn every_unpacker_referral_matches_a_reader_and_its_minimum_level() {
        for &(level, names) in UNPACKER_REFERRALS {
            for name in names {
                let record = format_record(name).unwrap_or_else(|| panic!("{name}"));
                assert!(record.provider.is_some(), "{name}");
                assert_eq!(record.level, level, "{name}");
                assert!(unpacker_referral(name).is_some());
            }
        }
        for name in [
            "KWAJ",
            "FreeArc",
            "StuffIt X",
            "EROFS file system",
            "QED disk image",
        ] {
            assert!(unpacker_referral(name).is_none());
        }
    }

    #[cfg(not(arcforge_variant = "unpacker-free"))]
    #[test]
    fn the_formats_that_arcforge_does_not_read_are_the_ones_named() {
        const NOT_READ_BY_ARCFORGE: [&str; 3] = ["FreeArc", "StuffIt X", "KWAJ"];
        for format in NOT_READ_BY_ARCFORGE {
            assert!(!opened_here(format), "{format}");
        }
        for head in [
            &b"7z\xbc\xaf\x27\x1c"[..],
            b"Rar!\x1a\x07",
            b"\x1f\x8b",
            b"MSCF",
            b"ArC\x01",
            b"StuffIt!",
            b"KWAJ\x88\xf0\x27\xd1",
            b"xar!",
            b"\x60\xea",
            b"ITSF",
            b"\xed\xab\xee\xdb",
            b"!BDN",
        ] {
            let Content::Archive(format) = recognize(head) else {
                panic!("{head:?} is not named");
            };
            assert_eq!(
                opened_here(format),
                !NOT_READ_BY_ARCFORGE.contains(&format),
                "{format}"
            );
        }
        // ArcForge itself points nowhere.
        assert!(!OpenFailure::UnsupportedFormat { format: "FreeArc" }.opens_in_arcforge());
    }

    /// The system's words name no way out, and the file is all right.
    #[test]
    fn too_many_open_files_ask_to_close_windows() {
        #[cfg(unix)]
        let code = rustix::io::Errno::MFILE.raw_os_error();
        #[cfg(windows)]
        let code = 4;
        let full = || io::Error::from_raw_os_error(code);
        let error = ArchiveError::from(full());
        let diagnosis = diagnose_open(Path::new("/nonexistent/arcforge.zip"), &error);
        let said = diagnosis.failure.explanation();
        assert!(said.contains("Close some windows"), "{said}");
        assert!(!said.contains("os error"), "{said}");
        assert!(
            diagnosis.technical.contains("os error"),
            "{}",
            diagnosis.technical
        );

        // Nor is it a change of the file, when it is opened again.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert_eq!(
            super::super::source::look_failed(&path, true, full()),
            error
        );
    }

    /// A file that changed while it was read is named as changed, never as
    /// damaged, even when its bytes now look like a damaged ZIP's: nothing
    /// is wrong with the file, so Scan for Entries is not offered and the
    /// CLI exits with the general archive failure.
    #[test]
    fn a_file_that_changed_while_it_was_read_is_not_called_damaged() {
        let folder =
            std::env::temp_dir().join(format!("arcforge-diagnosis-changed-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Zwölf café.zip");
        let mut zip = b"PK\x03\x04 a local header that leads nowhere ".to_vec();
        zip.extend_from_slice(b"PK\x05\x06");
        zip.extend_from_slice(&[0xff; 18]);
        std::fs::write(&path, &zip).unwrap();
        // Read as it is, the file is a damaged ZIP.
        assert!(matches!(
            diagnose_open(&path, &ArchiveError::InvalidArchive("bad".into())).failure,
            OpenFailure::Damaged { .. }
        ));
        let diagnosis = diagnose_open(&path, &ArchiveError::SourceChanged);
        let _ = std::fs::remove_dir_all(&folder);
        let failure = diagnosis.failure;
        assert_eq!(failure, OpenFailure::Changed);
        assert_eq!(diagnosis.technical, ArchiveError::SourceChanged.to_string());
        assert_eq!(
            failure.summary("Zwölf café.zip"),
            "“Zwölf café.zip” changed while ArcForge was reading it."
        );
        assert_eq!(
            failure.explanation(),
            "Another application may still be writing it, as a download or a copy does. Open it again when it has finished changing."
        );
        assert!(!failure.can_scan());
        assert_eq!(failure.type_example(), None);
        assert_eq!(failure.exit_code(), 4);
        assert_eq!(
            serde_json::to_value(&failure).unwrap(),
            serde_json::json!({ "kind": "changed" })
        );
    }
}
