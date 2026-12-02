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
