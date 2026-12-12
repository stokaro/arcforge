//! ZIP files that are packages of other formats: a digital signature that a
//! change would break, and the `mimetype` entry that EPUB and OpenDocument
//! files start with.

use super::super::{ArchiveEdits, ArchiveError, EntryId};
use super::crypt::Encryption;
use super::{ProviderRecord, SourceState};

/// The last bytes of the block of signatures Android puts between a
/// package's entries and its directory, for signature schemes 2 and later.
pub(super) const APK_SIGNING_MAGIC: &[u8; 16] = b"APK Sig Block 42";
/// The shortest such block: its size twice, and the magic bytes.
pub(super) const APK_SIGNING_BLOCK_MIN: u64 = 32;

/// The formats whose signature is in entries of the package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Signature {
    /// A signature file or its block in `META-INF`, as JAR, WAR, EAR, XPI
    /// and APK (scheme 1) packages have.
    Jar,
    /// Open Packaging Conventions: Office Open XML, XPS and VSIX.
    OpenPackaging,
    /// The XML signatures of OpenDocument and EPUB.
    Xml,
    NuGet,
    Msix,
}

impl Signature {
    /// What kind of signature an entry of this name is part of.
    fn of(name: &[u8]) -> Option<Self> {
        let name = std::str::from_utf8(name).ok()?.to_ascii_lowercase();
        if let Some(file) = name.strip_prefix("meta-inf/") {
            let block = |extension| {
                file.strip_suffix(extension)
                    .is_some_and(|stem| !stem.is_empty() && !stem.contains('/'))
            };
            return if [".sf", ".rsa", ".dsa", ".ec"].into_iter().any(block)
                || file.starts_with("sig-") && !file.contains('/')
            {
                Some(Self::Jar)
            } else if matches!(
                file,
                "documentsignatures.xml" | "macrosignatures.xml" | "signatures.xml"
            ) {
                Some(Self::Xml)
            } else {
                None
            };
        }
        let inside = |folder: &str| name.len() > folder.len() && name.starts_with(folder);
        if inside("_xmlsignatures/") || inside("package/services/digital-signature/") {
            return Some(Self::OpenPackaging);
        }
        match name.as_str() {
            ".signature.p7s" => Some(Self::NuGet),
            "appxsignature.p7x" => Some(Self::Msix),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Jar => "JAR signature",
            Self::OpenPackaging => "Office Open XML package signature",
            Self::Xml => "document signature",
            Self::NuGet => "NuGet package signature",
            Self::Msix => "MSIX package signature",
        }
    }
}

/// The signature files of a package, as record indexes.
pub(super) fn signature_files(
    records: &[ProviderRecord],
) -> impl Iterator<Item = (usize, Signature)> {
    records.iter().enumerate().filter_map(|(index, record)| {
        Signature::of(&record.raw.name)
            .filter(|_| !super::is_directory(record))
            .map(|kind| (index, kind))
    })
}

/// The entry that tells what kind of package an EPUB or OpenDocument file
/// is. Both formats ask for it as the first entry, stored, not encrypted and
/// without extra fields, so that it is readable at a fixed place.
pub(super) fn leading_mimetype(source: &SourceState) -> Option<usize> {
    let (index, first) = source
        .records
        .iter()
        .enumerate()
        .min_by_key(|(_, record)| record.raw.local_offset)?;
    (first.raw.name == b"mimetype"
        && first.raw.method() == 0
        && first.encryption == Encryption::None
        && source.records.iter().any(|record| {
            matches!(
                record.raw.name.as_slice(),
                b"META-INF/container.xml" | b"META-INF/manifest.xml"
            )
        }))
    .then_some(index)
}

/// Refuse a save that leaves a package signed but changed, or takes the
/// `mimetype` entry from its place. Deleting the signature in the same save
/// is the user's decision to have the package unsigned.
pub(super) fn check_edits(
    source: &SourceState,
    edits: ArchiveEdits<'_>,
) -> Result<(), ArchiveError> {
    let commented = ArchiveEdits {
        archive_comment: None,
        ..edits
    };
    if commented.is_empty() {
        // No signature in entries covers the archive comment.
        return Ok(());
    }
    let kept = |index: usize| !edits.removed.contains(&(index as EntryId));
    let signed: Vec<_> = signature_files(&source.records)
        .filter(|&(index, _)| kept(index))
        .collect();
    if let Some(&(_, kind)) = signed.first() {
        const SHOWN: usize = 6;
        let mut names: Vec<_> = signed
            .iter()
            .take(SHOWN)
            .map(|&(index, _)| String::from_utf8_lossy(&source.records[index].raw.name))
            .collect();
        if signed.len() > SHOWN {
            names.push(format!("{} more", signed.len() - SHOWN).into());
        }
        return Err(ArchiveError::Unsupported(format!(
            "the archive has a {} ({}), which this change would make invalid. Remove the signature with the program that made it, or delete its files in the same save to keep the archive unsigned",
            kind.label(),
            names.join(", "),
        )));
    }
    if let Some(index) = leading_mimetype(source) {
        let id = index as EntryId;
        let change = if !kept(index) {
            // With nothing left beside it there is no package to keep.
            let empty = edits.removed.len() as u64 == source.footer.count;
            (!empty).then_some("deleted")
        } else if edits.renamed.contains_key(&id) {
            Some("renamed")
        } else if matches!(
            edits.files.password,
            Some(
                super::super::PasswordChange::Set(_)
                    | super::super::PasswordChange::SetWithNames { .. }
            )
        ) {
            Some("encrypted")
        } else {
            None
        };
        if let Some(change) = change {
            return Err(ArchiveError::Unsupported(format!(
                "EPUB and OpenDocument files start with the entry mimetype as it is, so it cannot be {change}"
            )));
        }
    }
    Ok(())
}
