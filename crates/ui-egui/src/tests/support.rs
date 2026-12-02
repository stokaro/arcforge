//! The inspector reads the format support records (#42).

use super::*;

#[test]
fn the_inspector_names_the_provider_route_from_the_records() {
    assert_eq!(
        provider_implementation("zip-rs").as_deref(),
        Some("Native Rust, bundled")
    );
    assert_eq!(provider_implementation("no-such-provider"), None);
}

#[test]
fn disabled_operations_explain_why_once() {
    let fixture = Fixture::new(b"notes.txt");
    let snapshot = open_archive(
        &fixture.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(unavailable_reasons(snapshot.capabilities()).is_empty());

    let scanned = arcforge_core::archive::scan_entries(
        &fixture.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let reasons = unavailable_reasons(scanned.capabilities());
    assert_eq!(reasons.len(), 1, "{reasons:?}");
    assert!(
        reasons[0].contains("does not support saving"),
        "{reasons:?}"
    );
}

#[test]
fn unrecorded_sizes_show_as_unknown_never_as_zero() {
    let fixture = Fixture::new(b"notes.txt");
    let mut entry = fixture.document().snapshot.entries[0].clone();
    let known = jobs::FolderTotals::of(&entry);
    assert_eq!(known.known_size(), entry.recorded_size());

    entry.container = arcforge_core::archive::EntryFacts::default();
    let unknown = jobs::FolderTotals::of(&entry);
    assert_eq!(unknown.known_size(), None);
    assert_eq!(unknown.known_packed(), None);
    assert!(!jobs::PreviewLoad::Automatic.permits(&entry));
    assert_eq!(known_size(entry.recorded_size()), "Unknown");
    assert_eq!(known_ratio(None, Some(10)), "—");

    // A folder with one known and one unknown file is a lower bound.
    let mut folder = known;
    folder.add_for_test(unknown);
    assert_eq!(folder.known_size(), None);
    assert!(total_size(folder.size, folder.size_unknown).starts_with("At least "));
    assert_eq!(total_size(0, true), "Unknown");
}
