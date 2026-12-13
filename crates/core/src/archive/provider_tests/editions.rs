//! What an edition of the desktop app leaves of an open archive (#784).

use crate::BuildVariant;

use super::*;

const CHANGES: [ArchiveCapability; 8] = [
    ArchiveCapability::Delete,
    ArchiveCapability::EditComment,
    ArchiveCapability::NewFolder,
    ArchiveCapability::AddFiles,
    ArchiveCapability::CopyEntries,
    ArchiveCapability::ConvertFilenames,
    ArchiveCapability::SaveCopy,
    ArchiveCapability::ReplaceArchive,
];

/// The capabilities of an undamaged archive in the format with this ID.
fn capabilities(format: &str) -> ArchiveCapabilities {
    builtin_registry()
        .descriptors()
        .find_map(|provider| {
            let variant = provider.variants.iter().find(|item| item.id == format)?;
            Some(ArchiveCapabilities::new(provider, variant.clone()))
        })
        .unwrap_or_else(|| panic!("no provider has {format}"))
}

#[test]
fn the_free_edition_changes_zip_and_tar_but_renames_nothing_in_them() {
    for format in ["zip", "zip64", "tar-ustar", "tar-pax", "tar-gnu"] {
        let full = capabilities(format);
        let free = full.clone().for_edition(BuildVariant::Free);
        assert!(full.supports(ArchiveCapability::Rename), "{format}");
        assert!(!free.supports(ArchiveCapability::Rename), "{format}");
        assert!(!free.declares(ArchiveCapability::Rename), "{format}");
        assert_eq!(free.read_only, None, "{format}");
        for capability in CHANGES {
            assert_eq!(
                free.supports(capability),
                full.supports(capability),
                "{format} {capability:?}"
            );
        }
    }
}

#[test]
fn the_free_edition_opens_rar_and_7z_read_only_and_says_so() {
    for (format, label) in [("rar", "RAR"), ("7z", "7z")] {
        let full = capabilities(format);
        let free = full.clone().for_edition(BuildVariant::Free);
        let reason = format!(
            "This edition of ArcForge reads {label} archives but does not change them; extract the files to work with them."
        );
        assert_eq!(free.read_only.as_deref(), Some(reason.as_str()));
        for capability in CHANGES.into_iter().chain([ArchiveCapability::Rename]) {
            assert!(!free.supports(capability), "{format} {capability:?}");
            assert_eq!(
                free.unavailable_reason(capability).as_deref(),
                Some(reason.as_str()),
                "{format} {capability:?}"
            );
        }
        // Reading it is the same in every edition, and so is Repair, which
        // writes another file.
        for capability in [
            ArchiveCapability::List,
            ArchiveCapability::Preview,
            ArchiveCapability::Extract,
            ArchiveCapability::Test,
            ArchiveCapability::Hash,
            ArchiveCapability::Repair,
        ] {
            assert_eq!(
                free.supports(capability),
                full.supports(capability),
                "{format} {capability:?}"
            );
        }
    }
}

/// An archive that no edition can save keeps the reason it has.
#[test]
fn another_reason_for_a_read_only_archive_stays() {
    let nested = capabilities("rar").read_only("This archive is inside “a.zip”.".into());
    let free = nested.for_edition(BuildVariant::Free);
    assert_eq!(
        free.read_only_reason(ArchiveCapability::SaveCopy),
        Some("This archive is inside “a.zip”.")
    );
    let gzip = capabilities("gzip");
    assert_eq!(
        gzip.unavailable_reason(ArchiveCapability::SaveCopy),
        gzip.clone()
            .for_edition(BuildVariant::Free)
            .unavailable_reason(ArchiveCapability::SaveCopy)
    );
}

/// A document keeps its edition when the app reads its names another way or
/// opens its file again, and the second is not taken for another file.
#[test]
fn a_document_keeps_its_edition() {
    let fixture = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"notes")], b"");
    let archive = TempArchive::new(&fixture.bytes);
    let cancel = CancellationToken::new();
    let free = archive.open().for_edition(BuildVariant::Free);
    let again = revalidate_archive(&free, &ArchiveLimits::default(), &cancel).unwrap();
    let renamed = reinterpret(&free, &FilenamePolicy::default(), &cancel).unwrap();
    for snapshot in [&free, &again, &renamed] {
        assert!(!snapshot.capabilities().supports(ArchiveCapability::Rename));
        assert!(snapshot.capabilities().supports(ArchiveCapability::Delete));
        let error = plan_rename(
            snapshot,
            &BTreeSet::new(),
            RenameTarget::Entry(0),
            "other.txt",
            &cancel,
        )
        .unwrap_err();
        assert!(matches!(error, ArchiveError::Unsupported(_)), "{error}");
    }
}
